#!/bin/bash
# voice-dictate installer. Idempotent: every step checks first and skips what is already done.
#   install.sh            install or repair whatever is missing; never overwrites a changed managed file
#   install.sh --update   also replace managed files that differ from the skill's copy (keeps .bak)
#   install.sh --keep-fn  do not change the macOS "Press 🌐 key to" setting
# Managed files: server.py, eval_cleanup.py, voice-dictate.lua, the LaunchAgent plist.
# User-owned: cleanup_prompt.txt (copied only when missing), init.lua (only a require line is added).

set -uo pipefail
SKILL_DIR="$(cd "$(dirname "$0")/.." && pwd)"
ASSETS="$SKILL_DIR/assets"
APP="$HOME/voice-dictate"
HS_DIR="$HOME/.hammerspoon"
LABEL=com.voice-dictate.server
PLIST="$HOME/Library/LaunchAgents/$LABEL.plist"
PY="$APP/.venv/bin/python"
UID_NUM=$(id -u)
UPDATE=0; KEEP_FN=0; CHANGED=0; HS_CHANGED=0
for a in "$@"; do case "$a" in --update) UPDATE=1;; --keep-fn) KEEP_FN=1;; esac; done

step() { printf '\n## %s\n' "$1"; }
did()  { printf '   + %s\n' "$1"; }
skip() { printf '   = %s\n' "$1"; }
die()  { printf '   ! %s\n' "$1"; exit 1; }

[ "$(uname)" = "Darwin" ] || die "macOS only (Hammerspoon, launchd, MLX). Nothing installed."
export PATH="/opt/homebrew/bin:/usr/local/bin:$HOME/.local/bin:$PATH"

# Copy a managed file. Returns 0 when the installed copy now matches the skill's.
install_file() {  # src dst
  if [ ! -f "$2" ]; then mkdir -p "$(dirname "$2")"; cp "$1" "$2"; did "installed $2"; CHANGED=1; return 0; fi
  if cmp -s "$1" "$2"; then skip "$2 up to date"; return 0; fi
  if [ "$UPDATE" = 1 ]; then cp "$2" "$2.bak"; cp "$1" "$2"; did "updated $2 (previous copy in $2.bak)"; CHANGED=1; return 0; fi
  printf '   ? %s differs from the skill copy; left alone. Rerun with --update to replace it.\n' "$2"; return 1
}

step "Tools (Homebrew)"
command -v brew >/dev/null || die "Homebrew is missing. Install it from https://brew.sh (needs your password), then rerun."
if command -v rec >/dev/null; then skip "sox present"; else brew install sox && did "installed sox"; fi
if [ -d /Applications/Hammerspoon.app ]; then skip "Hammerspoon present"; else brew install --cask hammerspoon && did "installed Hammerspoon"; fi
if command -v uv >/dev/null; then skip "uv present"; else brew install uv && did "installed uv"; fi
HS=/opt/homebrew/bin/hs; [ -x "$HS" ] || HS=/usr/local/bin/hs

step "Python environment in $APP"
mkdir -p "$APP"
if [ -x "$PY" ]; then skip "venv present"; else uv venv --python 3.12 "$APP/.venv" >/dev/null && did "created venv (Python 3.12)"; fi
if "$PY" -c "import transformers, torch, mlx_lm" 2>/dev/null; then skip "python deps present"
else
  echo "   downloading python packages (a few minutes)..."
  uv pip install --python "$PY" "transformers[torch,audio]>=5.27.0" accelerate mlx-lm >/dev/null || die "pip install failed"
  did "installed transformers, torch, accelerate, mlx-lm"
fi

step "Server files"
install_file "$ASSETS/server.py" "$APP/server.py"
install_file "$ASSETS/dictate_llm.py" "$APP/dictate_llm.py"
install_file "$ASSETS/eval_cleanup.py" "$APP/eval_cleanup.py" >/dev/null
if [ -f "$APP/cleanup_prompt.txt" ]; then skip "cleanup_prompt.txt present (yours to edit)"; else cp "$ASSETS/cleanup_prompt.txt" "$APP/"; did "installed default cleanup_prompt.txt"; fi
if [ -f "$APP/dictionary.txt" ]; then skip "dictionary.txt present (yours to edit)"; else cp "$ASSETS/dictionary.txt" "$APP/"; did "installed starter dictionary.txt"; fi
if [ -f "$APP/corrections.txt" ]; then skip "corrections.txt present (yours to edit)"; else cp "$ASSETS/corrections.txt" "$APP/"; did "installed empty corrections.txt"; fi
if [ -s "$APP/warmup.wav" ]; then skip "warmup.wav present"
else
  say -o /tmp/voice-dictate-warmup.aiff "Please refactor the login handler and add unit tests." \
    && sox /tmp/voice-dictate-warmup.aiff -r 16000 -c 1 -b 16 "$APP/warmup.wav" && did "generated warmup.wav test clip"
fi

step "Models (Hugging Face cache)"
if "$PY" "$SKILL_DIR/scripts/hf_models.py" check >/dev/null 2>&1; then skip "both models cached"
else
  echo "   downloading ~3.5 GB of model weights (several minutes)..."
  "$PY" "$SKILL_DIR/scripts/hf_models.py" ensure | sed 's/^/   /' || die "model download failed"
  did "models downloaded"
fi

step "Background server (launchd)"
TMP_PLIST=$(mktemp); sed "s|__HOME__|$HOME|g" "$ASSETS/com.voice-dictate.server.plist" > "$TMP_PLIST"
mkdir -p "$HOME/Library/LaunchAgents"
RESTART=0
if [ ! -f "$PLIST" ]; then cp "$TMP_PLIST" "$PLIST"; did "installed $PLIST"; RESTART=1
elif cmp -s "$TMP_PLIST" "$PLIST"; then skip "plist up to date"
elif [ "$UPDATE" = 1 ]; then cp "$PLIST" "$PLIST.bak"; cp "$TMP_PLIST" "$PLIST"; did "updated plist"; RESTART=1
else printf '   ? %s differs; left alone (use --update)\n' "$PLIST"; fi
rm -f "$TMP_PLIST"
healthy() { curl -sf -m 2 http://127.0.0.1:8765/health >/dev/null; }
if ! launchctl print "gui/$UID_NUM/$LABEL" >/dev/null 2>&1; then
  launchctl bootstrap "gui/$UID_NUM" "$PLIST" && did "started server agent"
elif [ "$RESTART" = 1 ]; then
  # launchd unloads asynchronously: bootstrap right after bootout fails, so wait for the unload.
  launchctl bootout "gui/$UID_NUM/$LABEL" 2>/dev/null
  for _ in $(seq 1 20); do launchctl print "gui/$UID_NUM/$LABEL" >/dev/null 2>&1 || break; sleep 0.5; done
  launchctl bootstrap "gui/$UID_NUM" "$PLIST" && did "reloaded server agent with the new plist"
elif [ "$CHANGED" = 1 ] || ! healthy; then
  launchctl kickstart -k "gui/$UID_NUM/$LABEL" && did "restarted server agent"
else skip "server agent already running"; fi
printf '   waiting for the server'
for _ in $(seq 1 180); do curl -sf -m 2 http://127.0.0.1:8765/health >/dev/null && break; printf '.'; sleep 1; done; echo
curl -sf -m 2 http://127.0.0.1:8765/health >/dev/null && skip "server answering on 127.0.0.1:8765" || printf '   ! server not answering yet; check %s/server.log\n' "$APP"

step "Hammerspoon config"
mkdir -p "$HS_DIR"
BEFORE=$CHANGED; CHANGED=0; install_file "$ASSETS/voice-dictate.lua" "$HS_DIR/voice-dictate.lua" >/dev/null; HS_CHANGED=$CHANGED; CHANGED=$BEFORE
INIT="$HS_DIR/init.lua"
if [ ! -f "$INIT" ]; then printf 'require("voice-dictate")\n' > "$INIT"; did "created init.lua"; HS_CHANGED=1
elif grep -q 'require("voice-dictate")' "$INIT"; then skip "init.lua already loads voice-dictate"
else printf '\nrequire("voice-dictate")\n' >> "$INIT"; did "appended require(\"voice-dictate\") to your init.lua"; HS_CHANGED=1; fi
hs_wait() { for _ in $(seq 1 30); do [ "$("$HS" -c 'return "pong"' 2>/dev/null | tail -1)" = "pong" ] && return 0; sleep 0.5; done; return 1; }
module_loaded() { [ "$("$HS" -c 'return VoiceDictate and "yes" or "no"' 2>/dev/null | tail -1)" = "yes" ]; }
if ! pgrep -xq Hammerspoon; then open -a Hammerspoon && did "launched Hammerspoon"; hs_wait
elif [ "$HS_CHANGED" = 1 ] || ! module_loaded; then "$HS" -c 'hs.reload()' >/dev/null 2>&1; sleep 1; hs_wait; did "reloaded Hammerspoon config"
else skip "Hammerspoon already running with the current config"; fi
if [ "$("$HS" -c 'return hs.autoLaunch() and "yes" or "no"' 2>/dev/null | tail -1)" = "yes" ]; then skip "Hammerspoon launches at login"
elif [ "$("$HS" -c 'return hs.autoLaunch(true) and "yes" or "no"' 2>/dev/null | tail -1)" = "yes" ]; then did "Hammerspoon set to launch at login"
else printf '   ? could not set launch-at-login (Hammerspoon > Preferences > Launch at login)\n'; fi

step "macOS fn key"
if [ "$KEEP_FN" = 1 ]; then skip "left the fn key setting alone (--keep-fn)"
elif [ "$(defaults read com.apple.HIToolbox AppleFnUsageType 2>/dev/null)" = "0" ]; then skip "fn key already set to Do Nothing"
else defaults write com.apple.HIToolbox AppleFnUsageType -int 0 && did "set 'Press 🌐 key to' = Do Nothing (log out and in if fn still opens the emoji picker)"; fi

step "Manual steps that macOS does not let a script do"
if [ "$("$HS" -c 'return hs.accessibilityState() and "yes" or "no"' 2>/dev/null | tail -1)" = "yes" ]; then skip "Accessibility already granted to Hammerspoon"
else echo "   1. System Settings > Privacy & Security > Accessibility: turn on Hammerspoon, then 🎙 menu > Reload config"; fi
echo "   2. First dictation: allow Microphone access when macOS asks"
pgrep -qif "wispr" && echo "   3. Quit Wispr Flow: it also listens for the fn key"
echo
echo "Done. Run scripts/test.sh to verify, then hold fn and speak."
