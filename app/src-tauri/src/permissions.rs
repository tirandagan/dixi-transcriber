//! OS permission checks. macOS: Accessibility (paste and the key tap), Input Monitoring (the key
//! tap on some versions), Microphone. Other OSes need none of the first two; the mic is Unknown.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermState {
    Granted,
    Denied,
    Unknown,
    NotNeeded,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Permissions {
    pub accessibility: PermState,
    pub input_monitoring: PermState,
    pub microphone: PermState,
}

#[cfg(target_os = "macos")]
mod mac {
    use super::PermState;
    use core_foundation::base::TCFType;
    use core_foundation::boolean::CFBoolean;
    use core_foundation::dictionary::CFDictionary;
    use core_foundation::string::{CFString, CFStringRef};
    use std::ffi::c_void;

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn AXIsProcessTrusted() -> bool;
        fn AXIsProcessTrustedWithOptions(options: *const c_void) -> bool;
        static kAXTrustedCheckOptionPrompt: CFStringRef;
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGPreflightListenEventAccess() -> bool;
        fn CGRequestListenEventAccess() -> bool;
    }

    /// Shows the system Input Monitoring prompt (and lists the app in that pane).
    pub fn request_input_monitoring() {
        unsafe {
            CGRequestListenEventAccess();
        }
    }

    fn yes_no(b: bool) -> PermState {
        if b { PermState::Granted } else { PermState::Denied }
    }

    pub fn accessibility() -> PermState {
        yes_no(unsafe { AXIsProcessTrusted() })
    }

    pub fn input_monitoring() -> PermState {
        yes_no(unsafe { CGPreflightListenEventAccess() })
    }

    pub fn microphone() -> PermState {
        use objc2_av_foundation::{AVAuthorizationStatus, AVCaptureDevice, AVMediaTypeAudio};
        let Some(media) = (unsafe { AVMediaTypeAudio }) else {
            return PermState::Unknown;
        };
        match unsafe { AVCaptureDevice::authorizationStatusForMediaType(media) } {
            AVAuthorizationStatus::Authorized => PermState::Granted,
            AVAuthorizationStatus::Denied | AVAuthorizationStatus::Restricted => PermState::Denied,
            // NotDetermined: the first capture triggers the system prompt.
            _ => PermState::Unknown,
        }
    }

    pub fn request_accessibility() {
        unsafe {
            let key = CFString::wrap_under_get_rule(kAXTrustedCheckOptionPrompt);
            let opts = CFDictionary::from_CFType_pairs(&[(key, CFBoolean::true_value())]);
            AXIsProcessTrustedWithOptions(opts.as_concrete_TypeRef() as *const c_void);
        }
    }
}

/// Triggers the system microphone prompt by opening the input device once, briefly. macOS only
/// lists an app under Privacy > Microphone after it has asked, so "open settings" alone cannot help
/// before this ran.
pub fn request_microphone() {
    std::thread::spawn(|| {
        let mut rec = crate::audio::Recorder::new();
        match rec.start() {
            Ok(()) => {
                std::thread::sleep(std::time::Duration::from_millis(300));
                let _ = rec.stop();
            }
            Err(e) => log::warn!("microphone request: {e}"),
        }
    });
}

pub fn request_accessibility_prompt() {
    #[cfg(target_os = "macos")]
    mac::request_accessibility();
}

pub fn request_input_monitoring() {
    #[cfg(target_os = "macos")]
    mac::request_input_monitoring();
}

pub fn check() -> Permissions {
    #[cfg(target_os = "macos")]
    {
        Permissions {
            accessibility: mac::accessibility(),
            input_monitoring: mac::input_monitoring(),
            microphone: mac::microphone(),
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        Permissions {
            accessibility: PermState::NotNeeded,
            input_monitoring: PermState::NotNeeded,
            microphone: PermState::Unknown,
        }
    }
}

/// Show the system Accessibility prompt (macOS); no-op elsewhere.
pub fn request_accessibility() {
    #[cfg(target_os = "macos")]
    mac::request_accessibility();
}

/// Open the OS privacy pane for "accessibility" | "input_monitoring" | "microphone".
pub fn open_settings(which: &str) {
    #[cfg(target_os = "macos")]
    {
        let anchor = match which {
            "accessibility" => "Privacy_Accessibility",
            "input_monitoring" => "Privacy_ListenEvent",
            "microphone" => "Privacy_Microphone",
            _ => "Privacy",
        };
        let url = format!("x-apple.systempreferences:com.apple.preference.security?{anchor}");
        let _ = std::process::Command::new("open").arg(url).spawn();
    }
    #[cfg(target_os = "windows")]
    {
        if which == "microphone" {
            let _ = std::process::Command::new("cmd")
                .args(["/C", "start", "ms-settings:privacy-microphone"])
                .spawn();
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let _ = which;
}
