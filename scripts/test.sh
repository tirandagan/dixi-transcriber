#!/bin/bash
# voice-dictate end-to-end test: server, transcription, cleanup, Hammerspoon state.
#   test.sh          quick (about 5 s)
#   test.sh --full   also runs the six cleanup-prompt regression cases (about 30 s)
# Exit 0 when every automated check passes. The microphone path can only be tested by a person.

APP="$HOME/voice-dictate"
HS=/opt/homebrew/bin/hs; [ -x "$HS" ] || HS=/usr/local/bin/hs
fail=0
pass() { printf 'PASS  %s\n' "$1"; }
flunk() { printf 'FAIL  %s\n' "$1"; fail=1; }
hs_eval() { "$HS" -c "$1" 2>/dev/null | tail -1; }

echo "== voice-dictate test =="
if curl -sf -m 3 http://127.0.0.1:8765/health >/dev/null; then pass "server health"
else flunk "server not answering; run scripts/doctor.sh"; echo "== FAILED =="; exit 1; fi

[ -s "$APP/warmup.wav" ] || { flunk "no test clip at $APP/warmup.wav (install.sh generates it)"; echo "== FAILED =="; exit 1; }

raw=$(curl -s -m 60 -w '\n%{time_total}' -X POST --data "$APP/warmup.wav" "http://127.0.0.1:8765/transcribe?raw=1")
raw_text=$(printf '%s' "$raw" | sed '$d'); raw_time=$(printf '%s' "$raw" | tail -1)
if printf '%s' "$raw_text" | grep -qi "refactor the login handler"; then pass "raw transcription in ${raw_time}s: $raw_text"
else flunk "raw transcription wrong: '$raw_text'"; fi

clean=$(curl -s -m 120 -w '\n%{time_total}' -X POST --data "$APP/warmup.wav" "http://127.0.0.1:8765/transcribe")
clean_text=$(printf '%s' "$clean" | sed '$d'); clean_time=$(printf '%s' "$clean" | tail -1)
if printf '%s' "$clean_text" | grep -qi "login handler"; then pass "cleaned transcription in ${clean_time}s: $clean_text"
else flunk "cleaned transcription wrong or empty: '$clean_text' (server.log has the error; raw mode still works)"; fi

hs_up=no; for _ in $(seq 1 20); do [ "$(hs_eval 'return "pong"')" = "pong" ] && hs_up=yes && break; sleep 0.5; done  # a reload takes a few seconds
if [ "$hs_up" = yes ]; then
  pass "Hammerspoon reachable"
  [ "$(hs_eval 'return VoiceDictate and (VoiceDictate.tap:isEnabled() and "yes" or "no") or "no"')" = "yes" ] && pass "fn listener active" || flunk "dictation module not active in Hammerspoon (🎙 menu > Reload config)"
  if [ "$(hs_eval 'return hs.accessibilityState() and "yes" or "no"')" = "yes" ]; then pass "Accessibility granted"
  elif [ "$(find "$APP/last.wav" -mmin -1440 2>/dev/null)" ]; then printf 'WARN  Hammerspoon reports no Accessibility permission, but a dictation was recorded in the last day, so fn works; the flag can lag until Hammerspoon restarts\n'
  else flunk "Accessibility not granted: fn cannot be detected and text cannot be pasted"; fi
else
  flunk "Hammerspoon not reachable (not running, or hs.ipc not loaded)"
fi

if [ "${1:-}" = "--full" ]; then
  echo "-- cleanup prompt regression cases (eval_cleanup.py) --"
  (cd "$APP" && .venv/bin/python eval_cleanup.py 2>/dev/null | grep -vE '^(Fetching|system prompt)' ) || flunk "eval_cleanup.py failed"
fi

if [ "$fail" = 0 ]; then
  echo "== all automated checks passed =="
  echo "Now the human part: hold fn, say a sentence, release. You should hear Tink, then Pop, then see the text pasted (and on the clipboard)."
  echo "If you hear the sounds but nothing is pasted, check ls -l $APP/last.wav: a tiny file means Hammerspoon lacks Microphone permission."
  exit 0
fi
echo "== FAILED =="; exit 1
