---
version: 1
slug: "app-src-routes-page-svelte"
primary_target: "app/src/routes/+page.svelte"
related_targets: ["app/src/routes/settings/+page.svelte","app/src/routes/words/+page.svelte","app/src/routes/rules/+page.svelte","app/src/routes/pill/+page.svelte","app/src/routes/onboarding/+page.svelte"]
---

# Surface brief: voice-dictate main window (and its satellite windows)

Scope: the Tauri app's main window (Board, Words, Rules, Settings pages), first-run onboarding, and the floating state pill. Visitor mode: Operate.

Audience and job: someone who dictates into another app and comes here rarely: to see what was heard vs pasted, to teach a correction, to adjust the hotkey or cleanup, or to finish first-run setup. Task frequency: seconds per visit, a few visits a week. Important states: a dictation that fell back to raw, a correction just learned, models downloading, a permission not yet granted, recording/transcribing live.

Constraints: palette and faces pinned by the owner (navy #0A0E1C/#111830, orange #FB923C, teal #2DD4BF; Space Grotesk, Inter, JetBrains Mono). Content comes from ~/voice-dictate files. Keyboard-operable. Reduced motion respected.

## Direction contract

THESIS: Dictations are departures on a live board: every line is a row that keeps its identity, and anything that changed (a correction learned, a fallback to raw, a word taught) lights its row and holds the light until the user has looked. It refuses the category's grey settings app with a sidebar of toggles and a sortable table that forgets what just happened.

OWN-WORLD: Navy board (#0A0E1C) with slate panels (#111830) and hairline rules; uppercase JetBrains Mono column labels and tabular figures; Space Grotesk display numerals for the one thing that matters on each screen (the time of the selected dictation, the hotkey name, a count); Inter for sentences. Orange (#FB923C) is the alert that holds on a changed row and the fill of the primary action; teal (#2DD4BF) confirms (pasted, granted, loaded). A single dictation opens as a segmented pass: dashed dividers between HEARD, CHANGED, PASTED, with a scan-block texture (the audio's waveform strip) as the only ornament. With all content removed, the rules, the mono caps labels and one orange held row still say what it is.

STORY: The visitor sees at once that the app heard them and what it did about it; a lit row tells them something changed since last time; they open a row, read heard vs pasted, press Teach, and the row goes teal. In Settings they read the hotkey as a gate number and change it in place.

FIRST VIEWPORT (1440x900): top bar: name, four page tabs (Board, Words, Rules, Settings), right: mono status "LOCAL · READY · HOLD FN" with a teal dot. Below, the board fills the left 940px: columns TIME · HEARD · PASTED · TOOK · STATE in mono caps, rows at 44px with hairlines, newest first; the newest row (a corrected dictation) is lit orange and stays lit. Right 380px: the selected dictation as a segmented pass (time as display numerals, SEQ and timings in mono, HEARD, CHANGED lit orange, PASTED, then the primary action Teach a correction in orange). The pill, when recording, is a one-row strip of the same board: red dot, "Listening", release hint.

FORM: the dealt challenger Gate Board (vernacular-ephemera-boarding-pass-and-gate-board), chosen by the user over the assigned Steno Pad (candidate 5 of my list) and the pick (Marked Galley, candidate 1). seed:545700427d78a378. Raises kept from the declined hand: tabular discipline for numbers; selected row lifts and the rest dims; two type sizes with rank by weight and case; onboarding steps paired with their live proof; spacing on the row grid. Signature interaction: a row reranks and relights in place when a correction is learned (position animates, the orange hold stays until clicked). Motion grammar: rows move on one axis, 240 ms ease-out; the hold light fades only on acknowledgement; reduced motion snaps.

FINISH: unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance.
