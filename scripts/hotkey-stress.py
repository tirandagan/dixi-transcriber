#!/usr/bin/env python3
"""Drives Dixi with synthetic fn presses and checks app.log for every one of them.

macOS only. Needs pyobjc-framework-Quartz, and the terminal running it must be allowed under
System Settings > Privacy & Security > Accessibility (that is what lets a process post key events).
Dixi must be running with the fn hotkey in Hold mode. Nothing is spoken, so every dictation
transcribes silence and pastes nothing; the test only checks that each press is seen and acted on.

    python3 scripts/hotkey-stress.py            # all scenarios
    python3 scripts/hotkey-stress.py quick      # one scenario by name

Each scenario posts a pattern of fn down/up events, waits, then counts in ~/voice-dictate/app.log
how many "state: recording" lines appeared against how many presses it sent. A press that produced
no recording is a miss; the log lines around it are printed so the cause can be read.
"""
import os
import sys
import time

import Quartz

LOG = os.path.expanduser("~/voice-dictate/app.log")
FN_KEYCODE = 63


def post_fn(down: bool) -> None:
    ev = Quartz.CGEventCreateKeyboardEvent(None, FN_KEYCODE, down)
    Quartz.CGEventSetType(ev, Quartz.kCGEventFlagsChanged)
    Quartz.CGEventSetFlags(ev, Quartz.kCGEventFlagMaskSecondaryFn if down else 0)
    Quartz.CGEventPost(Quartz.kCGHIDEventTap, ev)


def post_key(keycode: int, down: bool) -> None:
    ev = Quartz.CGEventCreateKeyboardEvent(None, keycode, down)
    Quartz.CGEventPost(Quartz.kCGHIDEventTap, ev)


def press(hold_s: float) -> None:
    post_fn(True)
    time.sleep(hold_s)
    post_fn(False)


def log_size() -> int:
    try:
        return os.path.getsize(LOG)
    except OSError:
        return 0


def log_since(pos: int) -> str:
    with open(LOG, "r", encoding="utf-8", errors="replace") as f:
        f.seek(pos)
        return f.read()


def wait_quiet(seconds: float) -> None:
    """Waits until the log has been still for `seconds` (the last dictation has settled)."""
    last = log_size()
    still = 0.0
    while still < seconds:
        time.sleep(0.25)
        now = log_size()
        if now == last:
            still += 0.25
        else:
            still, last = 0.0, now


SCENARIOS = {}


def scenario(name):
    def wrap(fn):
        SCENARIOS[name] = fn
        return fn
    return wrap


@scenario("quick")
def quick():
    """Ten ordinary holds, well spaced."""
    for _ in range(10):
        press(0.7)
        time.sleep(1.8)
    return 10


@scenario("rapid")
def rapid():
    """Holds that begin while the previous dictation is still being transcribed."""
    for _ in range(10):
        press(0.6)
        time.sleep(0.15)
    return 10


@scenario("back-to-back")
def back_to_back():
    """Release and press again with almost no gap."""
    for _ in range(10):
        press(0.6)
        time.sleep(0.03)
    return 10


@scenario("lost-release")
def lost_release():
    """A press whose release never arrives (what the tray menu does), then a normal press."""
    n = 0
    for _ in range(5):
        post_fn(True)
        time.sleep(0.5)
        # no release
        time.sleep(1.0)
        press(0.7)
        n += 1
        time.sleep(1.8)
    return n


@scenario("stray-keys")
def stray_keys():
    """A letter pressed while fn is held (Hold mode cancels on another key), then clean holds."""
    n = 0
    for _ in range(5):
        post_fn(True)
        time.sleep(0.2)
        post_key(0, True)  # 'a'
        post_key(0, False)
        time.sleep(0.2)
        post_fn(False)
        time.sleep(1.0)
        press(0.7)
        n += 1
        time.sleep(1.8)
    return n


@scenario("short-taps")
def short_taps():
    """Taps under the minimum hold, which should cancel, followed by a real hold."""
    n = 0
    for _ in range(5):
        press(0.15)
        time.sleep(0.6)
        press(0.7)
        n += 1
        time.sleep(1.8)
    return n


def run(name) -> bool:
    fn = SCENARIOS[name]
    print(f"\n== {name}: {fn.__doc__.strip()}")
    pos = log_size()
    expected = fn()
    wait_quiet(2.0)
    text = log_since(pos)
    started = text.count("state: recording")
    downs = text.count("hotkey: Function down")
    ups = text.count("hotkey: Function up")
    ok = started == expected
    print(f"   sent {expected} presses; tap saw {downs} down / {ups} up; recordings started: {started} -> {'OK' if ok else 'MISS'}")
    if not ok:
        for line in text.splitlines():
            if "hotkey:" in line or "key:" in line or "state:" in line:
                print("   " + line[11:140])
    return ok


def main() -> int:
    if not os.path.exists(LOG):
        print("no app.log: is Dixi running?")
        return 2
    names = sys.argv[1:] or list(SCENARIOS)
    print("Dixi hotkey stress test. Keep your hands off the keyboard until it finishes.")
    time.sleep(1.0)
    results = {n: run(n) for n in names}
    bad = [n for n, ok in results.items() if not ok]
    print("\n" + ("all scenarios OK" if not bad else f"misses in: {', '.join(bad)}"))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
