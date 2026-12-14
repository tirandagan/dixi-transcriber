#!/bin/bash
# dixi-transcriber end-to-end test of the Dixi app.
#   test.sh                   quick checks (about 5 s)
#   test.sh --full            also runs the 17 cleanup-prompt regression checks (under a minute)
#   test.sh --wait-dictation  app without a self-test command: waits up to 90 s for you to dictate
#                             once, then shows what was heard and what was pasted
# Exit 0 when every automated check passes. The microphone path can only be tested by a person.

. "$(dirname "$0")/common.sh"
FULL=0; WAIT=0
for a in "$@"; do case "$a" in --full) FULL=1;; --wait-dictation) WAIT=1;; esac; done

fail=0
pass() { printf 'PASS  %s\n' "$1"; }
flunk() { printf 'FAIL  %s\n' "$1"; fail=1; }
note() { printf 'NOTE  %s\n' "$1"; }
# Run a command with a time limit (macOS has no timeout(1) by default).
limit() { local s=$1; shift; perl -e 'alarm shift; exec @ARGV' "$s" "$@"; }
TMP=$(mktemp -d); trap 'rm -rf "$TMP"' EXIT

show_entry() {  # one history.jsonl line -> "heard: ... / pasted: ..."
  local raw text
  raw=$(printf '%s' "$1" | sed -nE 's/.*"raw": ?"(([^"\\]|\\.)*)".*/\1/p')
  text=$(printf '%s' "$1" | sed -nE 's/.*"text": ?"(([^"\\]|\\.)*)".*/\1/p')
  printf '      heard:  %s\n      pasted: %s\n' "$raw" "$text"
}

# --- the app -----------------------------------------------------------------------------------
app_test() {
  echo "== Dixi test (app: $APP_PATH) =="
  app_running && pass "app running" || flunk "app not running (start it: open -a \"$APP_NAME\")"

  local f
  for f in cleanup_prompt.md dictionary.txt corrections.txt; do
    [ -f "$DATA/$f" ] && pass "$f present" || flunk "$f missing in $DATA (install.sh, or start the app once)"
  done
  for f in "$ASR_FILE:$ASR_BYTES" "$LLM_FILE:$LLM_BYTES"; do
    local name=${f%%:*} want=${f##*:}
    if [ "$(file_bytes "$DATA/models/$name")" = "$want" ]; then pass "model $name ($(human_bytes "$want"))"
    else flunk "model $name missing or incomplete (tray > Download models…, or install.sh)"; fi
  done

  # A test clip: the one install.sh made, or a fresh one from the macOS voice.
  local clip="$DATA/warmup.wav"
  if [ ! -s "$clip" ] && [ "$OS" = mac ]; then
    clip="$TMP/clip.wav"
    say -o "$clip" --file-format=WAVE --data-format=LEI16@16000 "Please refactor the login handler and add unit tests." 2>/dev/null
  fi

  if app_supports --selftest && [ -s "$clip" ]; then
    local out t0 t1
    t0=$(date +%s)
    out=$(limit 120 "$APP_BIN" --selftest "$clip" 2>&1); t1=$(date +%s)
    if printf '%s' "$out" | grep -qi "login handler"; then pass "app transcribed and cleaned the test clip in $((t1 - t0)) s: $(printf '%s' "$out" | tail -1 | cut -c1-160)"
    else flunk "app self-test did not return the expected text: $(printf '%s' "$out" | tail -3 | tr '\n' ' ' | cut -c1-200)"; fi
  else
    note "this app build has no --selftest command, so a clip cannot be transcribed by machine; the check is a real dictation landing in history.jsonl"
    if [ "$WAIT" = 1 ]; then
      local before after
      before=$(history_count)
      echo "      Hold the hotkey now, say a sentence, release. Waiting up to 90 s..."
      for _ in $(seq 1 90); do after=$(history_count); [ "$after" -gt "$before" ] && break; sleep 1; done
      if [ "$after" -gt "$before" ]; then pass "a dictation reached history.jsonl"; show_entry "$(history_last)"
      else flunk "no new dictation in history.jsonl within 90 s (no sound = Accessibility; sound but nothing = Microphone; see references/troubleshooting.md)"; fi
    else
      note "rerun with --wait-dictation and dictate while it waits to prove the whole path ($(history_count) dictations in history so far)"
    fi
  fi

  if [ "$FULL" = 1 ]; then
    echo "-- cleanup prompt regression cases --"
    if app_supports --eval; then limit 600 "$APP_BIN" --eval || flunk "eval cases failed"
    else note "skipped: this app build has no --eval command. Run them in the app: Rules > Run the 17 checks."; fi
  fi

  if [ "$fail" = 0 ]; then
    echo "== all automated checks passed =="
    echo "Now the human part: hold the hotkey (fn on a Mac), say a sentence, release. The pill shows the level while you speak, then the text is pasted (and stays on the clipboard)."
    exit 0
  fi
  echo "== FAILED =="; exit 1
}

if app_installed; then
  [ "$OS" = mac ] && { legacy_hs_module || legacy_agent_file; } && echo "NOTE  legacy pieces found: run install.sh --migrate"
  app_test
else echo "== Dixi test =="; echo "FAIL  Dixi is not installed; run scripts/doctor.sh, then scripts/install.sh"; exit 1
fi
