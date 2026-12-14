---
name: Dixi
description: Push-to-talk dictation read as a live departures board. Dark only, hairline-ruled, one orange light per screen.
world: "vernacular-ephemera-boarding-pass-and-gate-board"
colors:
  board: "#0a0e1c"
  panel: "#111830"
  panel-2: "#172042"
  line: "rgba(226, 232, 240, 0.1)"
  line-strong: "rgba(226, 232, 240, 0.2)"
  hot: "#fb923c"
  hot-hover: "#fda766"
  hot-ink: "#1a1206"
  hot-wash: "rgba(251, 146, 60, 0.14)"
  hot-wash-2: "rgba(251, 146, 60, 0.08)"
  ok: "#2dd4bf"
  ok-wash: "rgba(45, 212, 191, 0.1)"
  rec: "#f87171"
  text: "#e2e8f0"
  muted: "#8b96ae"
typography:
  display:
    fontFamily: "Space Grotesk, system-ui, sans-serif"
    fontSize: "44px"
    fontWeight: 700
    lineHeight: 1.05
    letterSpacing: "-0.02em"
    fontVariation: "tabular-nums"
  display-gate:
    fontFamily: "Space Grotesk, system-ui, sans-serif"
    fontSize: "104px"
    fontWeight: 700
    lineHeight: 0.9
    letterSpacing: "-0.03em"
    fontVariation: "tabular-nums"
  display-time:
    fontFamily: "Space Grotesk, system-ui, sans-serif"
    fontSize: "34px"
    fontWeight: 700
    lineHeight: 1.05
    letterSpacing: "-0.02em"
    fontVariation: "tabular-nums"
  headline:
    fontFamily: "Space Grotesk, system-ui, sans-serif"
    fontSize: "28px"
    fontWeight: 700
    lineHeight: 1.05
    letterSpacing: "-0.02em"
  title:
    fontFamily: "Inter, system-ui, sans-serif"
    fontSize: "16px"
    fontWeight: 600
    lineHeight: 1.3
  body:
    fontFamily: "Inter, system-ui, sans-serif"
    fontSize: "14px"
    fontWeight: 400
    lineHeight: 1.5
    fontFeature: "cv11, ss01"
  body-small:
    fontFamily: "Inter, system-ui, sans-serif"
    fontSize: "13px"
    fontWeight: 400
    lineHeight: 1.5
  label:
    fontFamily: "JetBrains Mono, ui-monospace, monospace"
    fontSize: "11px"
    fontWeight: 500
    lineHeight: 1
    letterSpacing: "0.12em"
  label-dense:
    fontFamily: "JetBrains Mono, ui-monospace, monospace"
    fontSize: "10px"
    fontWeight: 500
    lineHeight: 1
    letterSpacing: "0.12em"
  stamp:
    fontFamily: "JetBrains Mono, ui-monospace, monospace"
    fontSize: "11px"
    fontWeight: 600
    lineHeight: 1
    letterSpacing: "0.1em"
  figure:
    fontFamily: "JetBrains Mono, ui-monospace, monospace"
    fontSize: "13px"
    fontWeight: 500
    lineHeight: 1
    fontVariation: "tabular-nums"
  code:
    fontFamily: "JetBrains Mono, ui-monospace, monospace"
    fontSize: "13px"
    fontWeight: 400
    lineHeight: 1.7
rounded:
  stamp: "3px"
  xs: "4px"
  s: "8px"
  base: "12px"
  full: "999px"
spacing:
  xs: "4px"
  sm: "8px"
  md: "12px"
  lg: "16px"
  xl: "20px"
  2xl: "24px"
  gutter: "32px"
  row: "44px"
components:
  button-primary:
    backgroundColor: "{colors.hot}"
    textColor: "{colors.hot-ink}"
    typography: "{typography.body-small}"
    rounded: "{rounded.s}"
    height: "36px"
    padding: "0 16px"
  button-primary-hover:
    backgroundColor: "{colors.hot-hover}"
  button-primary-disabled:
    backgroundColor: "transparent"
    textColor: "{colors.muted}"
  button-quiet:
    backgroundColor: "transparent"
    textColor: "{colors.text}"
    typography: "{typography.body-small}"
    rounded: "{rounded.s}"
    height: "36px"
    padding: "0 16px"
  button-quiet-disabled:
    textColor: "{colors.muted}"
  field:
    backgroundColor: "{colors.board}"
    textColor: "{colors.text}"
    rounded: "{rounded.s}"
    height: "36px"
    padding: "0 12px"
  chip-filter:
    backgroundColor: "transparent"
    textColor: "{colors.muted}"
    typography: "{typography.body-small}"
    rounded: "{rounded.full}"
    height: "32px"
    padding: "0 12px"
  chip-filter-selected:
    backgroundColor: "{colors.hot-wash-2}"
    textColor: "{colors.text}"
  nav-tab:
    textColor: "{colors.muted}"
    typography: "{typography.body}"
    height: "56px"
    padding: "0 12px"
  nav-tab-active:
    textColor: "{colors.text}"
  stamp-lit:
    backgroundColor: "{colors.hot}"
    textColor: "{colors.hot-ink}"
    typography: "{typography.stamp}"
    rounded: "{rounded.stamp}"
    padding: "5px 7px"
  board-row:
    backgroundColor: "transparent"
    textColor: "{colors.text}"
    height: "{spacing.row}"
    padding: "0 16px"
  board-row-selected:
    backgroundColor: "{colors.panel-2}"
  panel:
    backgroundColor: "{colors.panel}"
    rounded: "{rounded.base}"
    padding: "20px 24px"
  pass-segment:
    backgroundColor: "{colors.panel}"
    padding: "16px 20px"
  pass-segment-changed:
    backgroundColor: "{colors.hot-wash-2}"
    textColor: "{colors.hot}"
  pill:
    backgroundColor: "{colors.panel}"
    textColor: "{colors.text}"
    rounded: "{rounded.base}"
    width: "280px"
    height: "44px"
    padding: "0 16px"
  switch-on:
    backgroundColor: "{colors.ok-wash}"
    textColor: "{colors.ok}"
    rounded: "{rounded.full}"
    width: "40px"
    height: "22px"
---

# Design System: Dixi

## Overview

**Creative North Star: "The Gate Board"**

Dixi's windows are a departures board for dictations. Every dictation is a row that keeps its place and its identity; the board is navy, ruled with hairlines, labelled in uppercase mono, and lit in exactly one place: the row that changed since the user last looked. The user is mid-task in another application and comes here for seconds, so the system is built to be read at a glance from across the room: two type sizes per screen, ranked by weight and case, and colour reserved for state. Orange is the light that holds on a changed row and the fill of the one primary action; teal confirms that something is local, granted, loaded or pasted; red appears only while the microphone is open.

The world is dark only. Surfaces are the navy board (`board`) with slate panels (`panel`) sitting on it, and a slightly brighter slate (`panel-2`) for the one selected thing. Structure is drawn, not filled: 10% and 20% white hairlines separate columns, rows and segments; dashed hairlines mark the perforations of a single dictation's pass. There are no drop shadows, no gradients, no illustration. The only ornament is the scan block under a pass's time: the microphone level strip when it was recorded, or a barcode keyed from the entry's id when it was not. The brand mark (a boarding pass shaped like a speech bubble, its three cutouts forming a waveform) and the lowercase `dixi` wordmark in Space Grotesk belong to the same material.

Density is operational, not editorial: 44px rows, 32px gutters, 16 to 24px panel padding, and sentences that fit on one line. Motion is one-axis and short (240ms, ease-out): rows reorder and relight in place when a correction is learned; the orange hold fades only when the row is opened; reduced motion snaps.

**Key Characteristics:**
- Navy board, slate panels, hairline rules; depth by tone, never by shadow.
- One orange light per screen: the unacknowledged row's inverted stamp, or the primary action.
- Teal confirms, red records, grey waits; no other hues.
- Three faces with fixed jobs: Space Grotesk for the one big number or headline, Inter for sentences, JetBrains Mono for labels, states and every figure.
- Rows at 44px on solid hairlines; segments of a pass on dashed hairlines.
- Rows move on one axis in 240ms and hold their light until looked at.

## Colors

A navy ground with three state hues, each with a single washed tint; every structural line is translucent white.

### Primary
- **Gate Orange** (`hot`, #fb923c): the held light. Fills the inverted STATE stamp on a row the user has not opened yet, tints the CHANGED segment of a pass, fills the primary button, underlines the active page tab, outlines keyboard focus, and colours the caret and text selection. On a screen with nothing new it appears once, on the primary action, or not at all.
- **Orange Lift** (`hot-hover`, #fda766): the primary button's hover fill only.
- **Orange Ink** (`hot-ink`, #1a1206): the near-black text that sits on an orange fill (primary button, lit stamp). Never white on orange.
- **Orange Wash** (`hot-wash`, 14% orange) and **Orange Wash Light** (`hot-wash-2`, 8% orange): background tints for a selected filter chip, the current onboarding step, the CHANGED segment, and the hover of a remove control. The tint is always a wash over the panel, never a solid.

### Secondary
- **Local Teal** (`ok`, #2dd4bf): confirmation and provenance. The LOCAL · READY status chip and its dot, PASTED and LEARNED stamps, GRANTED and LOADED states, a switch that is on, the "Learned" segment, and quiet one-line notes such as "Both models are on this computer." Teal is text, dots and a 10% wash (`ok-wash`, the on-switch track); it never fills a button.

### Tertiary
- **Recording Red** (`rec`, #f87171): live microphone only. The pill's dot, its level meter, its border at 45% alpha, and the top-bar chip while recording. It appears nowhere else.

### Neutral
- **Board Navy** (`board`, #0a0e1c): the window ground, the inside of fields and editors, the track of switches and segmented controls.
- **Panel Slate** (`panel`, #111830): every panel, the board header row, the pass, the pill, the onboarding rail.
- **Panel Lift** (`panel-2`, #172042): the selected board row, the checked segment of a segmented control, inline code in rendered rules.
- **Signal White** (`text`, #e2e8f0): primary copy, the wordmark, the stub of the mark, display numerals.
- **Grid Grey** (`muted`, #8b96ae): column labels, secondary sentences, timings, the HEARD column, struck-through "from" text, inactive tabs and chips, knobs when off.
- **Hairline** (`line`, 10% white) and **Hairline Strong** (`line-strong`, 20% white): `line` draws column dividers, row rules and panel borders; `line-strong` draws dashed segment dividers, the borders of fields, quiet buttons, chips and the pill.

### Named Rules
**The One Light Rule.** Orange marks what changed and the one thing to do about it. If two unrelated elements on a screen are orange, one of them is wrong.

**The Wash Rule.** A state hue tints a surface only as a wash (8 to 14% alpha over the panel). Solid orange is reserved for the stamp and the primary button; solid teal and red are never fills.

**The Hairline Rule.** Structure is drawn with translucent white lines at 10% or 20%, never with filled bands or borders in a hue. A hue on a border means a state (focus, recording, pasted), not a container.

## Typography

**Display Font:** Space Grotesk (with system-ui, sans-serif)
**Body Font:** Inter (with system-ui, sans-serif)
**Label/Mono Font:** JetBrains Mono (with ui-monospace, monospace)

**Character:** A board-room pairing. Space Grotesk is loud and tight and appears once per screen: the gate code (the hotkey), the time of the selected dictation, a count, a page headline. Inter carries every sentence at 14px with the `cv11` and `ss01` alternates. JetBrains Mono in small uppercase caps does the work of a printed board: column labels, states, timings and sequence numbers, all tabular. The faces never trade jobs. All three are self-hosted woff2 subsets, swapped in, with Latin and Latin Extended ranges.

### Hierarchy
- **Display Gate** (700, 104px, 0.9, -0.03em, uppercase): the hotkey as a gate code in the Settings hotkey panel. Onboarding's hotkey step sets the same device at 120px on its wider stage.
- **Display** (700, 44px, 1.05, -0.02em): onboarding step headlines, the Words counts, the Rules score. Balanced wrapping on headlines.
- **Display Time** (700, 34px, 1.05): the selected dictation's time at the head of its pass.
- **Headline** (700, 28px, 1.05, -0.02em): page titles on Words and Rules, the empty board's one line. The `dixi` wordmark is the same face at 19px.
- **Title** (Inter 600, 16px, 1.3): panel headings (Hotkey, Dictation, Models). Setting names and onboarding step names are Inter 600 at body size.
- **Body** (Inter 400, 14px, 1.5): sentences, HEARD and PASTED text, the pass. Onboarding's lead paragraph is 16px/1.6 in `muted` at 62ch.
- **Body Small** (Inter 400, 13px): explanatory lines under a setting, notes, errors, timings in the board, chip and button text (600 for buttons, 500 for chips and tabs). Explanations cap at 56 to 64ch.
- **Label** (Mono 500, 11px, 0.12em, uppercase): column headers, segment headings (HEARD, CHANGED, PASTED), definition terms, the status chip, the board footer. The dense variant at 10px is used for pass field labels, column heads inside a pass, the onboarding rail's local line and the version line.
- **Stamp** (Mono 600, 11px, 0.1em, uppercase): a state word: CORRECTED, PASTED, RAW, EMPTY, LEARNED, TAUGHT, GRANTED, DENIED, LOADED, NOW, DONE.
- **Figure** (Mono 500, 13px, tabular): times, seconds, sizes, sequence numbers. The pill's hint and PASTED tag are Mono 600 at 10px.
- **Code** (Mono 400, 13px, 1.7): the rules editor; dictionary and correction cells are Mono 500 13px.

### Named Rules
**The Three Faces Rule.** Space Grotesk for the one big thing on a screen, Inter for sentences, JetBrains Mono for labels, states and figures. A number set in Inter or a sentence set in mono is a defect.

**The Tabular Rule.** Every figure is JetBrains Mono with tabular numerals, right-aligned when it sits in a column. Times, durations and counts line up down the board.

**The Two Sizes Rule.** A screen ranks with two sizes and the rest is done with weight, case and colour: one display size, one body size, and mono caps labels. Headings between 16px and 28px exist, but no screen uses more than one of them beside the body.

## Layout

The window is a fixed-height grid: a 56px top bar (wordmark, four page tabs, the status chip right-aligned) over a main region that never scrolls as a page; panels and lists scroll inside themselves. Pages pad 24px top and bottom and use the 32px gutter (`gutter`) left and right. Gaps between panels and columns are 24px; inside a panel, content sits 20px from the top and 24px from the sides (the pass and column panels use 16 to 20px); stacked controls are 8 to 14px apart.

The Board is two columns: the list fills the remaining width and the selected dictation's pass takes a fixed 380px on the right, appearing only when a row is open. The board table has five columns, Time (76px), Heard, Pasted (both flexible), Took (84px, right-aligned) and State (124px), headed by a 40px slate row and filled with 44px rows (`row`) on hairlines, newest first. Settings is a 7:6 two-column grid of panels, each setting a 64px-minimum row with its control on the right. Words is a 5:7 split of two panels, each a 44px-row list with an add line at the foot. Rules is a 1:1 split of editor and checks. Onboarding is a 340px slate rail of four steps beside a stage padded 64px top and 72px sides, capped at 920px. The pill is a single 280 by 44px strip.

Density is operational: one line per row, truncated with an ellipsis rather than wrapped; explanations capped at about 60ch; display numerals given room (the gate code sits in a 120px-minimum cell with a dashed rule to its right). There are no breakpoints; the window is a desktop webview and the layouts are fixed grids with flexible middle columns.

## Elevation & Depth

Flat, by tone. Depth is three slates: the board, the panel on it, and the lifted panel for the one selected thing (a board row, a checked segment). Hairlines at 10% and 20% white do the separating. There are no drop shadows on panels, the pass, the pill or buttons. The single incidental shadow in the build is a 1px, 40% black lift under the checked segment of a segmented control, so that it reads as a key sitting proud of its track. Focus glows are the other exception: a 3px wash of orange around a focused field or search, and a 2px orange outline on everything else.

### Shadow Vocabulary
- **Segment lift** (`box-shadow: 0 1px 2px rgba(0, 0, 0, 0.4)`): the checked key of a segmented control only.
- **Field focus glow** (`box-shadow: 0 0 0 3px rgba(251, 146, 60, 0.2)`): fields and the search box on focus, together with an orange border.
- **Tab underline** (`box-shadow: inset 0 -2px 0 var(--hot)`): the active page tab's 2px orange rule, drawn inset so the bar's hairline stays flush.

### Named Rules
**The Flat Board Rule.** Surfaces are flat at rest and flat on hover. Depth comes from `panel` over `board` and `panel-2` for selection; a shadow is never used to make a panel float.

## Shapes

Soft-cornered tickets on a square board. Panels, the pass, the pill and the board frame use a 12px radius (`base`); controls that sit inside them use 8px (`s`): buttons, fields, the search box, the segmented control's track. The row stamp is a 3px chip of orange; kbd caps and the focus ring are 4px. Filter chips and the switch track are fully round (`full`). Rows themselves are never rounded; they are cut by hairlines and the frame's corner clips the first and last.

Borders are 1px hairlines: `line` on panels and between rows, `line-strong` on things you can press or type into. Dashed `line-strong` is the perforation of a pass: it separates the HEARD, CHANGED, PASTED segments, divides a gate numeral from its description, and tops the add line of a word list. Solid hairlines list; dashed hairlines segment. The scan block is a flat-topped barcode at 20% white with crisp edges, or a strip of level bars at 22% white; both are the only decorative shape in the system and only appear under a pass's time.

## Components

### Buttons
Short, flat, sentence-case, one primary per view.
- **Shape:** softly rounded (8px), 36px tall, 16px side padding, Inter 600 13px, 8px icon gap.
- **Primary:** Gate Orange fill with Orange Ink text; hover lifts to Orange Lift. Disabled drops the fill entirely and shows a 1px inset `line-strong` ring with `muted` text, so a disabled primary reads as a quiet outline, not as faded orange.
- **Quiet:** transparent with a 1px `line-strong` border and `text` colour; hover brightens the border to `muted` and adds a 4% white wash. Disabled greys the text and thins the border to `line`.
- **Focus:** the global 2px orange outline, 2px offset. Colour and border transitions run 160ms on the shared ease.
- **Icon buttons** (close, remove): 32px square, `muted`, 8px or 6px radius, hover to `text` on a 6% white wash; a remove control hovers to orange on `hot-wash-2`.

### Chips
Filter toggles on the Board: Today, Fell back to raw, Taught, each with its count.
- **Style:** fully round, 32px tall, 12px side padding, 1px `line-strong` border, `muted` Inter 500 13px with the count in mono 11px.
- **State:** hover brightens text and border; pressed turns the border orange, the fill `hot-wash-2`, the text `text` and the count orange.

### Cards / Containers
Panels are the ticket stock.
- **Corner Style:** 12px.
- **Background:** `panel` on the `board` ground.
- **Shadow Strategy:** none; see Elevation.
- **Border:** 1px `line`.
- **Internal Padding:** 20px 24px for settings panels; 16px 20px per segment in the pass; column panels put their header at 18px 20px and their lists flush.

### Inputs / Fields
- **Style:** `board` fill inside a `panel`, 1px `line-strong` border, 8px radius, 36px tall, 12px side padding; placeholder in `muted`. Textareas keep the same stroke with 10px 12px padding and vertical resize. Selects hide the native arrow and draw a 12px grey chevron at the right.
- **Focus:** border to orange plus the 3px orange glow; the global outline is suppressed in its favour. The rules editor, which is borderless on `board`, focuses with a 2px inset 50% orange ring instead.
- **Inline cells** (Words): borderless mono 13px cells, 32px tall, 6px radius; hover shows a `line` border, focus an orange border on `board`.
- **Search:** a 32px field with a 14px stroke icon on the left and a `/` kbd cap on the right; focus-within applies the field focus treatment.
- **Error:** a 13px line in orange under the control, with `role="alert"`.

### Navigation
- **Top bar:** 56px, `line` hairline below, 32px gutters. The `dixi` wordmark (Space Grotesk 700 19px, -0.02em) leads; four tabs follow in Inter 500 at 12px side padding, `muted` at rest, `text` on hover, `text` with a 2px inset orange underline when current. Focus pulls the outline 4px inward so it stays inside the bar.
- **Status chip:** right-aligned mono label in teal with an 8px teal dot, "LOCAL · READY · HOLD FN"; the dot and text turn red while recording, orange while transcribing, grey when off.
- **Onboarding rail:** a 340px slate column; steps are 52px rows on hairlines with a mono number, Inter 600 title and a NOW or DONE stamp (orange, teal when done); the current step sits on `hot-wash`.

### Segmented Control
A radio group drawn as keys in a track: 3px padding, 1px `line-strong` border, 8px radius, `board` fill; keys 28px tall, 14px padding, Inter 500 13px, `muted`; the checked key fills `panel-2`, turns `text`, and carries the 1px segment lift. Arrow keys move the selection.

### Switch
A 40 by 22px fully round track on `board` with a `line-strong` border and a 16px `muted` knob; on, the track washes teal with a teal border, the knob slides 18px and turns teal, and a mono ON label beside it goes teal. Transitions use the 240ms `move` duration.

### The Board Row (signature)
A 44px row with five hairline-divided cells: mono tabular time in `muted`, HEARD in `muted`, PASTED in `text`, took in `muted` mono, and a STATE stamp. The stamp is mono 600 11px caps coloured by tone: teal for PASTED, TAUGHT and confirmations, orange for CORRECTED and LEARNED, grey for RAW and EMPTY. A row the user has not opened is lit: its stamp inverts to solid orange with Orange Ink text (3px radius, 5px 7px padding) and its time turns orange. Opening a row sets it on `panel-2` and dims the other rows' PASTED text. Hover is a 3.5% white wash; focus is the orange outline pulled 2px inside with no radius. Rows animate position and arrival on one axis in 240ms ease-out, or snap under reduced motion.

### The Pass (signature)
The selected dictation as a boarding pass in the right column: a 12px-radius slate panel whose segments are separated by dashed `line-strong` perforations. The head carries the time in Display Time, a close control, a four-field strip (SEQ, DAY, HEAR, CLEAN as 10px mono labels over 13px mono figures, divided by hairlines) and the scan block. Then HEARD (`muted` body), CHANGED (an `hot-wash-2` segment with an orange label; each change is struck-through `muted` text, a grey arrow, and the replacement in orange 600, with its source in mono 11px below), PASTED (`text`), and an optional Learned segment in teal. Actions sit at the foot: a full-width primary Teach a correction, then quiet Copy again and Paste again side by side. The teach form swaps in a textarea with Learn this correction as primary and Cancel as quiet.

### The Pill (signature)
A 280 by 44px slate strip with a `line-strong` border and 12px radius, on a transparent window: an 8px dot, a 13px Inter 500 line, and a mono 600 10px tag at the right. Recording turns the dot and border red, shows a 2px red level meter under the line, pulses the dot (a 5px red ring fading out, 0.9s alternating), and hints RELEASE FN in `muted`; transcribing turns the dot orange; pasted turns the dot and border teal and tags PASTED in teal.

## Do's and Don'ts

### Do:
- **Do** keep one orange light per screen: the lit stamp of a row not yet opened, or the primary action; never both for unrelated things.
- **Do** set every figure in JetBrains Mono with tabular numerals, right-aligned in a column, and every label in mono 500 11px uppercase at 0.12em tracking.
- **Do** draw structure with hairlines (`line` for lists and panels, `line-strong` for controls) and reserve dashed hairlines for the segments of one pass or one gate panel.
- **Do** put Orange Ink (#1a1206) on orange fills and keep text on slate as Signal White or Grid Grey.
- **Do** lay rows on the 44px grid and gutters at 32px; keep panel padding at 20 to 24px and control gaps at 8 to 14px.
- **Do** move rows on one axis in 240ms ease-out, hold a row's light until it is opened, and snap under `prefers-reduced-motion`.
- **Do** show state the instant it changes with a stamp word and a dot (LOADED, GRANTED, PASTED), never with a spinner alone.

### Don't:
- **Don't** add drop shadows to panels, the pass, the pill or buttons; depth is `panel` over `board` and `panel-2` for selection.
- **Don't** fill a surface with solid teal or red, or tint a surface with more than a 14% wash of any state hue.
- **Don't** use a fourth face, a light theme, gradients, or illustration; the scan block under a pass's time is the only ornament.
- **Don't** set a number in Inter, a sentence in mono, or a heading in a weight below 600.
- **Don't** mark a state with colour alone; every state carries its word (the stamp) and every audio cue has its visual counterpart in the pill.
- **Don't** round rows or make a panel's content scroll the window; lists scroll inside their panel and the window stays fixed.
