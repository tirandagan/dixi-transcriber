#!/bin/bash
# Shared paths and detection for the dixi-transcriber scripts. Sourced, never run.
# Dixi, the desktop app (Tauri), keeps its data in ~/voice-dictate and its models in ~/voice-dictate/models.

SKILL_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ASSETS="$SKILL_DIR/assets"
DATA="$HOME/voice-dictate"
REPO=tirandagan/dixi-transcriber
APP_NAME="Dixi"
BUNDLE_ID=com.tirandagan.dixi

# Pieces the old Hammerspoon version left behind; install.sh --migrate removes them
HS_DIR="$HOME/.hammerspoon"
LEGACY_LABEL=com.voice-dictate.server
LEGACY_PLIST="$HOME/Library/LaunchAgents/$LEGACY_LABEL.plist"
UID_NUM=$(id -u)

# Models the app uses: file name, expected bytes, download URL
ASR_FILE=cohere-transcribe-2.0-nano-Q8_0.gguf
ASR_BYTES=527797280
ASR_URL="https://huggingface.co/handy-computer/cohere-transcribe-2.0-nano-gguf/resolve/main/$ASR_FILE"
LLM_FILE=Qwen3-4B-Instruct-2507-Q4_K_M.gguf
LLM_BYTES=2497281120
LLM_URL="https://huggingface.co/unsloth/Qwen3-4B-Instruct-2507-GGUF/resolve/main/$LLM_FILE"

# os: mac | linux | windows | other
case "$(uname -s)" in
  Darwin) OS=mac ;;
  Linux) OS=linux ;;
  MINGW*|MSYS*|CYGWIN*) OS=windows ;;
  *) OS=other ;;
esac

# Where the app lives, and its executable. APP_PATH is empty when the app is not installed.
APP_PATH=""; APP_BIN=""
case "$OS" in
  mac)
    for p in "/Applications/$APP_NAME.app" "$HOME/Applications/$APP_NAME.app"; do
      [ -d "$p" ] && APP_PATH="$p" && break
    done
    if [ -n "$APP_PATH" ]; then
      exe=$(defaults read "$APP_PATH/Contents/Info" CFBundleExecutable 2>/dev/null)
      [ -n "$exe" ] && [ -x "$APP_PATH/Contents/MacOS/$exe" ] && APP_BIN="$APP_PATH/Contents/MacOS/$exe"
      [ -z "$APP_BIN" ] && APP_BIN=$(find "$APP_PATH/Contents/MacOS" -maxdepth 1 -type f -perm -u+x 2>/dev/null | head -1)
    fi ;;
  linux)
    for p in "$HOME/.local/bin/dixi" "$HOME/Applications/dixi.AppImage" /usr/bin/dixi; do
      [ -x "$p" ] && APP_PATH="$p" && APP_BIN="$p" && break
    done
    if [ -z "$APP_PATH" ]; then
      p=$(ls -t "$HOME"/Applications/dixi_*.AppImage "$HOME"/Downloads/dixi_*.AppImage 2>/dev/null | head -1)
      [ -n "$p" ] && [ -x "$p" ] && APP_PATH="$p" && APP_BIN="$p"
    fi ;;
esac

app_installed() { [ -n "$APP_PATH" ]; }

app_version() {
  case "$OS" in
    mac) defaults read "$APP_PATH/Contents/Info" CFBundleShortVersionString 2>/dev/null ;;
    *) basename "$APP_PATH" | sed -nE 's/.*_([0-9][0-9.]*)_.*/\1/p' ;;
  esac
}

# Running? On Linux the pattern ends at the binary name so it never matches this skill's own path
# (.../skills/dixi-transcriber/scripts/...).
app_running() {
  case "$OS" in
    mac) pgrep -f "$APP_NAME.app/Contents/MacOS/" >/dev/null ;;
    linux) pgrep -f '(^|/)dixi([_.][^ /]*\.AppImage)?( |$)' >/dev/null ;;
    *) return 1 ;;
  esac
}

# Does the installed binary understand a command-line flag? Checked by looking for the flag's text
# in the binary, so the app is never launched just to ask.
app_supports() { [ -n "$APP_BIN" ] && LC_ALL=C grep -aq -- "$1" "$APP_BIN" 2>/dev/null; }

# Old-version detection
legacy_hs_module() { [ -f "$HS_DIR/voice-dictate.lua" ]; }
legacy_hs_required() { [ -f "$HS_DIR/init.lua" ] && grep -q '^[^-]*require("voice-dictate")' "$HS_DIR/init.lua"; }
legacy_agent_file() { [ -f "$LEGACY_PLIST" ]; }
legacy_agent_loaded() { [ "$OS" = mac ] && launchctl print "gui/$UID_NUM/$LEGACY_LABEL" >/dev/null 2>&1; }
legacy_installed() { legacy_hs_module || legacy_hs_required || legacy_agent_file || legacy_agent_loaded; }

# Follows symlinks: the models may be links into a Hugging Face cache.
file_bytes() { stat -Lf %z "$1" 2>/dev/null || stat -Lc %s "$1" 2>/dev/null || echo 0; }
human_bytes() { awk -v b="$1" 'BEGIN { if (b >= 1e9) printf "%.2f GB", b/1e9; else printf "%d MB", b/1e6 }'; }

# Count real dictations in history.jsonl (not learn lines). Matches both spaced ("mode": "clean")
# and compact ("mode":"clean") JSON.
history_count() { local n; n=$(grep -cE '"mode": ?"(clean|raw)"' "$DATA/history.jsonl" 2>/dev/null); echo "${n:-0}"; }
history_last() { grep -E '"mode": ?"(clean|raw)"' "$DATA/history.jsonl" 2>/dev/null | tail -1; }
