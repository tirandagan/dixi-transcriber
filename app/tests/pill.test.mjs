// The pill's own words, snapshotted so a change to what users read is made on purpose.
// Run: npm test (node --test; Node strips the types from src/lib/pill.ts).
import { test } from "node:test";
import assert from "node:assert/strict";

const { pillView, clock, meter, bars, QUIET } = await import(new URL("../src/lib/pill.ts", import.meta.url).href);

const base = { phase: "Idle", text: "", detail: "", reason: null, note: null, key: "FN", toggle: false, edits: 0, seconds: 0 };
const show = (over) => {
  const v = pillView({ ...base, ...over });
  return [v.tone, v.line, v.sub, v.tag, v.wide ? "wide" : "narrow"].join(" | ");
};

test("pill copy snapshot", () => {
  const got = [
    show({}),
    show({ phase: "Recording", seconds: 4.6 }),
    show({ phase: "Recording", seconds: 72, toggle: true }),
    show({ phase: "Recording", detail: "Listening · 1 in progress", seconds: 1 }),
    show({ phase: "Transcribing" }),
    show({ phase: "Transcribing", detail: "Loading models… your words are saved" }),
    show({ phase: "Pasted", text: "Send it to Jacqui." }),
    show({ phase: "Pasted", text: "Send it to Jacqui.", edits: 2 }),
    show({ phase: "Pasted", text: "hi", reason: { kind: "fallback", text: "Pasted as heard", hint: "cleanup took too long", tag: "AS HEARD", tone: "ok" } }),
    show({ phase: "Idle", reason: { kind: "too_short", text: "Too quick to catch", hint: "hold fn a little longer", tag: "TOO SHORT", tone: "off" } }),
    show({ phase: "Error", detail: "the speech engine stopped answering" }),
    show({ phase: "Idle", note: { text: "Pasted as spoken", tag: "NO CLEANUP" } }),
    show({ phase: "Paused" }),
  ];
  assert.deepEqual(got, [
    "off | Ready |  |  | narrow",
    "rec | Listening… |  | 0:04 · RELEASE FN | wide",
    "rec | Listening… |  | 1:12 · TAP FN TO STOP | wide",
    "rec | Listening · 1 in progress |  | 0:01 · RELEASE FN | wide",
    "hot | Transcribing… |  |  | narrow",
    "hot | Loading models… your words are saved |  |  | narrow",
    "ok | Send it to Jacqui. |  | PASTED | narrow",
    "ok | Send it to Jacqui. |  | PASTED · 2 EDITS | narrow",
    "ok | Pasted as heard | cleanup took too long | AS HEARD | wide",
    "off | Too quick to catch | hold fn a little longer | TOO SHORT | wide",
    "hot | the speech engine stopped answering |  | ERROR | wide",
    "ok | Pasted as spoken |  | NO CLEANUP | narrow",
    "off | Paused |  |  | narrow",
  ]);
});

test("a reason outranks a note, recording outranks both", () => {
  const reason = { kind: "silence", text: "Didn't hear any words", hint: "", tag: "NOTHING HEARD", tone: "off" };
  assert.equal(pillView({ ...base, reason, note: { text: "x" } }).line, "Didn't hear any words");
  assert.equal(pillView({ ...base, phase: "Recording", reason, note: { text: "x" } }).line, "Listening…");
});

test("clock and meter", () => {
  assert.equal(clock(0), "0:00");
  assert.equal(clock(59.9), "0:59");
  assert.equal(clock(600), "10:00");
  assert.equal(meter(0), 0);
  assert.equal(meter(1), 1);
  assert.ok(meter(0.001) < QUIET, "a quiet room reads as a pause");
  assert.ok(meter(0.05) > 0.5, "ordinary speech fills half the bar");
});

test("bars settle to a floor and follow the newest level in the middle", () => {
  assert.deepEqual(bars([]), [0.18, 0.18, 0.18, 0.18, 0.18]);
  const b = bars([0, 0, 0, 0, 1]);
  assert.equal(b[2], 1);
  assert.equal(b.length, 5);
});

test("onboarding next-step copy snapshot", async () => {
  const { nextStep } = await import(new URL("../src/lib/pill.ts", import.meta.url).href);
  const kinds = ["too_short", "silence", "muted", "filler_only", "cancelled", "escaped", "busy", "paused", "paste_blocked", "clipboard_only", "fallback", "mic"];
  const got = kinds.map((kind) => {
    const n = nextStep({ kind, text: "", hint: "cleanup took too long", tag: "", tone: "off" }, "fn", false);
    return `${kind}${n.fix ? ` [${n.fix}]` : ""}: ${n.text}`;
  });
  assert.deepEqual(got, [
    "too_short: Hold fn down the whole time you speak, and let go when you're done.",
    "silence: Start speaking right after the tone, in your normal voice. If it keeps happening, test the microphone in Settings.",
    "muted: Your microphone sent no sound at all. Check it isn't muted, and that it's the input your computer is using.",
    "filler_only: Hold fn and say a full sentence.",
    "cancelled: Any other key cancels while you hold fn. Keep your hands off the keyboard while you speak.",
    "escaped: Escape cancels a dictation. Hold fn again when you're ready.",
    "busy: A microphone test is running. Try again when it ends.",
    "paused: Dictation is paused. Choose Resume listening for the key in the menu bar, then try again.",
    "paste_blocked [permissions]: Dixi needs Accessibility to type into other apps. Switch it on in step 1; until then, your words wait on the clipboard.",
    "clipboard_only: Pasting is off in Settings, so your words go to the clipboard for you to paste.",
    "fallback: Your words were pasted as heard, without tidying: cleanup took too long. The next one is usually tidied.",
    "mic [permissions]: Dixi couldn't open a microphone. Allow Microphone in step 1, or plug one in.",
  ]);
});
