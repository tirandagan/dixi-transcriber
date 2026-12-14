#!/usr/bin/env python3
"""Drives Dixi with synthetic fn presses and checks app.log for every one of them.

macOS only. Needs pyobjc-framework-Quartz, and the terminal running it must be allowed under
System Settings > Privacy & Security > Accessibility (that is what lets a process post key events).
Dixi must be running with the fn hotkey in Hold mode. Nothing is spoken, so every dictation
transcribes silence and pastes nothing; the test only checks that each press is seen and acted on.

    python3 scripts/hotkey-stress.py            # all scenarios
    python3 scripts/hotkey-stress.py quick      # one scenario by name
    python3 scripts/hotkey-stress.py queued     # presses during transcription are queued, in order

Each scenario posts a pattern of fn down/up events, waits, then counts in ~/voice-dictate/app.log
how many "state: recording" lines appeared against how many presses it sent. A press that produced
no recording is a miss; the log lines around it are printed so the cause can be read.

What the log says for one dictation (lines in order; # is the dictation's number):

    hotkey: Function down -> Event(Down)        the tap saw the press
    key: Down in idle (0 ms old, 0 in progress)  the state loop read it
    state: recording
    hotkey: Function up -> Event(Up)
    key: Up in recording (0 ms old, 0 in progress)
    queue: #7 submitted (1.5 s, 0 ahead)         handed to the engine
    state: transcribing
    deliver: #7 pasted | deliver: #7 nothing to paste | deliver: #7 failed: ...
    state: pasted | state: idle

A press while an earlier dictation is still being transcribed is queued, not dropped:

    key: Down in transcribing (0 ms old, 1 in progress)
    state: recording                              recording starts at once
    queue: #8 submitted (1.5 s, 1 ahead)
    deliver: #7 ...                               delivered in the order spoken
    deliver: #8 ...

Other lines worth knowing: "deliver: #7 cleanup did not answer in time, pasting the transcript"
(the cleanup deadline), "engine: ... restarting it" and "queue: #7 sent again as #9" (a hung
engine was replaced), "hotkey: the system disabled the key tap; switched it back on (1 so far)"
(macOS turned the key tap off and it was re-enabled), "audio: input ready on <device>" (the
microphone is open ahead of the next press).

The "stall" scenario is not in the default run: start Dixi with DIXI_TAP_STALL_MS=1500 in its
environment, which stalls the key tap once on the first hotkey event so macOS disables the tap;
the scenario then checks it was switched back on and that the presses after it still record.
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


@scenario("queued")
def queued():
    """Long holds, each pressed again 20 ms after the last release, so every press after the first
    lands while the previous dictation is with the engine. Every one must record and be delivered,
    in order."""
    for _ in range(6):
        press(1.5)
        time.sleep(0.02)
    return 6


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


@scenario("stall")
def stall():
    """The key tap stalls once (DIXI_TAP_STALL_MS) and macOS disables it; it must come back."""
    n = 0
    for _ in range(4):
        press(0.7)
        n += 1
        time.sleep(2.5)
    return n


# Scenarios that need Dixi started in a special way; run them by name.
OPT_IN = {"stall"}


def delivered_in_order(text: str) -> bool:
    """The dictation numbers on "deliver: #N" lines only ever go up."""
    seen = []
    for line in text.splitlines():
        if "deliver: #" in line and "cleanup did not answer" not in line:
            try:
                seen.append(int(line.split("deliver: #", 1)[1].split()[0]))
            except (IndexError, ValueError):
                pass
    return seen == sorted(seen)


def run(name) -> bool:
    fn = SCENARIOS[name]
    print(f"\n== {name}: {' '.join(fn.__doc__.split())}")
    pos = log_size()
    expected = fn()
    wait_quiet(2.0)
    text = log_since(pos)
    started = text.count("state: recording")
    downs = text.count("hotkey: Function down")
    ups = text.count("hotkey: Function up")
    ok = started == expected
    extra = ""
    if name == "queued":
        queued_presses = text.count("key: Down in transcribing")
        submitted = text.count("queue: #")
        delivered = text.count("deliver: #") - text.count("cleanup did not answer")
        in_order = delivered_in_order(text)
        extra = f"; pressed while transcribing: {queued_presses}; submitted {submitted}, delivered {delivered}, in order: {in_order}"
        ok = ok and submitted >= expected and delivered >= expected and in_order
    if name == "stall":
        back = "switched it back on" in text
        extra = f"; tap re-enabled: {back}"
        ok = ok and back
    print(f"   sent {expected} presses; tap saw {downs} down / {ups} up; recordings started: {started}{extra} -> {'OK' if ok else 'MISS'}")
    if not ok:
        for line in text.splitlines():
            if any(k in line for k in ("hotkey:", "key:", "state:", "queue:", "deliver:", "engine:")):
                print("   " + line[11:160])
    return ok


def main() -> int:
    if not os.path.exists(LOG):
        print("no app.log: is Dixi running?")
        return 2
    names = sys.argv[1:] or [n for n in SCENARIOS if n not in OPT_IN]
    print("Dixi hotkey stress test. Keep your hands off the keyboard until it finishes.")
    time.sleep(1.0)
    results = {n: run(n) for n in names}
    bad = [n for n, ok in results.items() if not ok]
    print("\n" + ("all scenarios OK" if not bad else f"misses in: {', '.join(bad)}"))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
