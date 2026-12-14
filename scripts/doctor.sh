#!/bin/bash
# voice-dictate doctor: reports the state of every piece and changes nothing.
# Exit 0 = everything works, 1 = something needs install.sh or a manual step, 2 = unsupported OS.

SKILL_DIR="$(cd "$(dirname "$0")/.." && pwd)"
ASSETS="$SKILL_DIR/assets"
APP="$HOME/voice-dictate"
HS_DIR="$HOME/.hammerspoon"
LABEL=com.voice-dictate.server
PLIST="$HOME/Library/LaunchAgents/$LABEL.plist"
PY="$APP/.venv/bin/python"
HS=/opt/homebrew/bin/hs; [ -x "$HS" ] || HS=/usr/local/bin/hs
UID_NUM=$(id -u)

problems=0; warnings=0
ok()   { printf 'ok       %s\n' "$1"; }
bad()  { printf 'PROBLEM  %s\n         fix: %s\n' "$1" "$2"; problems=$((problems+1)); }
warn() { printf 'warn     %s\n         fix: %s\n' "$1" "$2"; warnings=$((warnings+1)); }
info() { printf 'info     %s\n' "$1"; }
hs_eval() { "$HS" -c "$1" 2>/dev/null | tail -1; }

echo "== voice-dictate doctor =="

# --- platform -------------------------------------------------------------------------------
if [ "$(uname)" != "Darwin" ]; then
  echo "PROBLEM  this setup is macOS-only (Hammerspoon, launchd, MLX). OS: $(uname)"
  exit 2
fi
ok "macOS $(sw_vers -productVersion) on $(uname -m)"
[ "$(uname -m)" = "arm64" ] || warn "Intel Mac: MLX cleanup model needs Apple silicon" "install with DICTATE_CLEANUP=0 (raw transcripts only)"

# --- tools ------------------------------------------------------------------------------------
command -v brew >/dev/null && ok "Homebrew" || bad "Homebrew missing" "install from https://brew.sh then rerun install.sh"
REC=""; for p in /opt/homebrew/bin/rec /usr/local/bin/rec; do [ -x "$p" ] && REC="$p" && break; done
[ -n "$REC" ] && ok "sox rec at $REC" || bad "sox (rec) missing" "install.sh runs: brew install sox"
[ -d /Applications/Hammerspoon.app ] && ok "Hammerspoon installed" || bad "Hammerspoon not installed" "install.sh runs: brew install --cask hammerspoon"
command -v uv >/dev/null && ok "uv" || bad "uv missing" "install.sh runs: brew install uv"

# --- python env and files ----------------------------------------------------------------------
if [ -x "$PY" ]; then
  ok "venv $APP/.venv"
  if "$PY" -c "import transformers, torch, mlx_lm" 2>/dev/null; then ok "python deps (transformers, torch, mlx_lm)"
  else bad "python deps incomplete" "install.sh reinstalls them"; fi
else
  bad "venv missing at $APP/.venv" "install.sh creates it"
fi

check_file() {  # name, installed path, bundled path
  if [ ! -f "$2" ]; then bad "$1 missing" "install.sh copies it"
  elif cmp -s "$2" "$3"; then ok "$1 matches skill"
  else warn "$1 differs from the skill's copy (customized or outdated)" "install.sh --update replaces it (keeps a .bak)"; fi
}
check_file "server.py" "$APP/server.py" "$ASSETS/server.py"
check_file "dictate_llm.py" "$APP/dictate_llm.py" "$ASSETS/dictate_llm.py"
check_file "eval_cleanup.py" "$APP/eval_cleanup.py" "$ASSETS/eval_cleanup.py"
[ -f "$APP/cleanup_prompt.txt" ] && ok "cleanup_prompt.txt present (user-editable)" || bad "cleanup_prompt.txt missing" "install.sh copies the default"
[ -f "$APP/dictionary.txt" ] && ok "dictionary.txt present ($(grep -cv '^\s*#' "$APP/dictionary.txt" 2>/dev/null) terms)" || warn "dictionary.txt missing" "install.sh copies a starter file"
[ -f "$APP/corrections.txt" ] && ok "corrections.txt present ($(grep -c -- '->' "$APP/corrections.txt" 2>/dev/null) learned pairs)" || warn "corrections.txt missing" "install.sh copies an empty one"
[ -s "$APP/warmup.wav" ] && ok "warmup.wav" || warn "warmup.wav missing (slower first dictation, no test clip)" "install.sh generates it"

if [ -x "$PY" ]; then
  if "$PY" "$SKILL_DIR/scripts/hf_models.py" check >/dev/null 2>&1; then ok "both models cached"
  else bad "a model is not downloaded" "install.sh downloads it (~3.5 GB total)"; fi
fi

# --- launchd server ------------------------------------------------------------------------------
if [ -f "$PLIST" ]; then
  if sed "s|__HOME__|$HOME|g" "$ASSETS/com.voice-dictate.server.plist" | cmp -s - "$PLIST"; then ok "LaunchAgent plist matches skill"
  else warn "LaunchAgent plist differs from the skill's copy" "install.sh --update replaces it"; fi
else
  bad "LaunchAgent plist missing" "install.sh installs it"
fi
if launchctl print "gui/$UID_NUM/$LABEL" 2>/dev/null | grep -q 'state = running'; then ok "server agent running"
elif launchctl print "gui/$UID_NUM/$LABEL" >/dev/null 2>&1; then bad "server agent loaded but not running" "see $APP/server.log; launchctl kickstart -k gui/$UID_NUM/$LABEL"
else bad "server agent not loaded" "install.sh loads it"; fi
if curl -sf -m 3 http://127.0.0.1:8765/health >/dev/null; then ok "server answers on 127.0.0.1:8765"
else bad "server not answering on 127.0.0.1:8765" "wait ~20 s after start; otherwise read $APP/server.log"; fi

# --- Hammerspoon ---------------------------------------------------------------------------------
[ -f "$HS_DIR/voice-dictate.lua" ] && check_file "voice-dictate.lua" "$HS_DIR/voice-dictate.lua" "$ASSETS/voice-dictate.lua" || bad "~/.hammerspoon/voice-dictate.lua missing" "install.sh copies it"
if [ -f "$HS_DIR/init.lua" ] && grep -q 'require("voice-dictate")' "$HS_DIR/init.lua"; then ok "init.lua requires voice-dictate"
else bad "init.lua does not load voice-dictate" "install.sh adds require(\"voice-dictate\")"; fi
if pgrep -xq Hammerspoon; then
  ok "Hammerspoon running"
  if [ -x "$HS" ] && [ "$(hs_eval 'return "pong"')" = "pong" ]; then
    ok "hs command line reaches Hammerspoon"
    case "$(hs_eval 'return hs.accessibilityState() and "yes" or "no"')" in
      yes) ok "Accessibility permission granted" ;;
      *) if [ -s "$APP/history.jsonl" ] && grep -q '"mode": "clean"' "$APP/history.jsonl" && [ "$(find "$APP/last.wav" -mmin -1440 2>/dev/null)" ]; then
           warn "Hammerspoon reports no Accessibility permission, yet dictations happened in the last day (flag can lag until Hammerspoon restarts)" "if fn works, ignore; otherwise System Settings > Privacy & Security > Accessibility > enable Hammerspoon"
         else
           bad "Accessibility permission NOT granted (fn and paste cannot work)" "System Settings > Privacy & Security > Accessibility > enable Hammerspoon, then menu 🎙 > Reload config"
         fi ;;
    esac
    case "$(hs_eval 'return VoiceDictate and (VoiceDictate.tap:isEnabled() and "yes" or "disabled") or "missing"')" in
      yes) ok "dictation module loaded, fn listener active"
           [ "$(hs_eval 'return tostring(VoiceDictate.rec)')" != "nil" ] || bad "Hammerspoon cannot find sox rec" "brew install sox, then reload config" ;;
      disabled) bad "fn listener disabled" "menu 🎙 > Reload config; check Hammerspoon console for errors" ;;
      *) bad "dictation module not loaded in Hammerspoon" "menu 🎙 > Reload config (or: $HS -c 'hs.reload()'); check Hammerspoon console" ;;
    esac
    [ "$(hs_eval 'return hs.autoLaunch() and "yes" or "no"')" = "yes" ] && ok "Hammerspoon launches at login" || warn "Hammerspoon does not launch at login" "install.sh sets it ($HS -c 'hs.autoLaunch(true)')"
  else
    bad "hs command line cannot reach Hammerspoon (hs.ipc not loaded)" "menu 🎙 > Reload config, or quit and reopen Hammerspoon"
  fi
else
  bad "Hammerspoon not running" "open -a Hammerspoon"
fi

# --- macOS settings that fight the fn key ---------------------------------------------------------
fnuse=$(defaults read com.apple.HIToolbox AppleFnUsageType 2>/dev/null || echo unset)
[ "$fnuse" = "0" ] && ok "fn key set to Do Nothing" || warn "fn key still has a system action (AppleFnUsageType=$fnuse)" "System Settings > Keyboard > 'Press 🌐 key to' = Do Nothing (install.sh sets it)"
pgrep -qif "wispr" && warn "Wispr Flow is running and also listens for fn" "quit Wispr Flow while using voice-dictate"
info "microphone permission cannot be read; macOS asks on the first dictation (grant it to Hammerspoon)"

echo "== $problems problem(s), $warnings warning(s) =="
[ "$problems" -eq 0 ] && exit 0 || exit 1
