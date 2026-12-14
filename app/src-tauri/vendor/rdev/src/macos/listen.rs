#![allow(improper_ctypes_definitions)]
use crate::macos::common::*;
use crate::rdev::{Event, ListenError};
use cocoa::base::nil;
use cocoa::foundation::NSAutoreleasePool;
use core_graphics::event::{CGEventTapLocation, CGEventType};
use std::os::raw::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

static mut GLOBAL_CALLBACK: Option<Box<dyn FnMut(Event)>> = None;

/// Patched for Dixi: the tap, kept so the callback can re-enable it.
static mut TAP: CFMachPortRef = std::ptr::null();

/// Patched for Dixi: how many times macOS disabled the tap and it was switched back on.
pub static TAP_REENABLED: AtomicUsize = AtomicUsize::new(0);

#[link(name = "Cocoa", kind = "framework")]
extern "C" {}

unsafe extern "C" fn raw_callback(
    _proxy: CGEventTapProxy,
    _type: CGEventType,
    cg_event: CGEventRef,
    _user_info: *mut c_void,
) -> CGEventRef {
    // Patched for Dixi: macOS switches a tap off when its callback is slow
    // (kCGEventTapDisabledByTimeout) or while secure input is on (kCGEventTapDisabledByUserInput)
    // and tells the callback once. Upstream ignored that, so the hotkey stayed dead until relaunch.
    // Switch it straight back on; nothing else happens here, so this path stays fast.
    if matches!(_type, CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput) {
        if !TAP.is_null() {
            CGEventTapEnable(TAP, true);
            TAP_REENABLED.fetch_add(1, Ordering::Relaxed);
        }
        return cg_event;
    }
    let opt = KEYBOARD_STATE.lock();
    if let Ok(mut keyboard) = opt {
        if let Some(event) = convert(_type, &cg_event, &mut keyboard) {
            if let Some(callback) = &mut GLOBAL_CALLBACK {
                callback(event);
            }
        }
    }
    // println!("Event ref END {:?}", cg_event_ptr);
    // cg_event_ptr
    cg_event
}

pub fn listen<T>(callback: T) -> Result<(), ListenError>
where
    T: FnMut(Event) + 'static,
{
    unsafe {
        GLOBAL_CALLBACK = Some(Box::new(callback));
        let _pool = NSAutoreleasePool::new(nil);
        let tap = CGEventTapCreate(
            CGEventTapLocation::HID, // HID, Session, AnnotatedSession,
            kCGHeadInsertEventTap,
            CGEventTapOption::ListenOnly,
            kCGEventMaskForKeys,
            raw_callback,
            nil,
        );
        if tap.is_null() {
            return Err(ListenError::EventTapError);
        }
        TAP = tap;
        let _loop = CFMachPortCreateRunLoopSource(nil, tap, 0);
        if _loop.is_null() {
            return Err(ListenError::LoopSourceError);
        }

        let current_loop = CFRunLoopGetCurrent();
        CFRunLoopAddSource(current_loop, _loop, kCFRunLoopCommonModes);

        CGEventTapEnable(tap, true);
        CFRunLoopRun();
    }
    Ok(())
}
