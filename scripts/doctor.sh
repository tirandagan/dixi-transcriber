#!/bin/bash
# dixi-transcriber doctor: reports the state of every piece of the Dixi app and changes nothing.
# Exit 0 = everything works, 1 = something needs install.sh or a manual step, 2 = unsupported OS.
#   doctor.sh          also loads the models once (dixi --selftest, 5-20 s) to see which backend runs
#   doctor.sh --quick  skips that

. "$(dirname "$0")/common.sh"
QUICK=0; for a in "$@"; do case "$a" in --quick) QUICK=1 ;; esac; done

problems=0; warnings=0
ok()   { printf 'ok       %s\n' "$1"; }
bad()  { printf 'PROBLEM  %s\n         fix: %s\n' "$1" "$2"; problems=$((problems+1)); }
warn() { printf 'warn     %s\n         fix: %s\n' "$1" "$2"; warnings=$((warnings+1)); }
info() { printf 'info     %s\n' "$1"; }

echo "== Dixi doctor =="

# --- platform -------------------------------------------------------------------------------
case "$OS" in
  mac)
    ok "macOS $(sw_vers -productVersion) on $(uname -m)"
    [ "$(uname -m)" = "arm64" ] || warn "Intel Mac: release builds are for Apple silicon only" "build from source (install.sh --from-source)" ;;
  linux)
    distro=$(. /etc/os-release 2>/dev/null && printf '%s' "$PRETTY_NAME")
    ok "Linux ${distro:-$(uname -r)} on $(uname -m)"
    case "${XDG_SESSION_TYPE:-unknown}" in
      x11) ok "X11 session (hotkey and paste work)" ;;
      wayland) warn "Wayland session: the global hotkey and auto-paste are best effort (text still lands on the clipboard)" "log in with an X11 session (\"Ubuntu on Xorg\") for reliable hotkey and paste" ;;
      *) info "session type unknown (XDG_SESSION_TYPE unset); hotkey and paste need X11" ;;
    esac ;;
  windows)
    echo "PROBLEM  these scripts do not manage Windows. Install the app by hand from"
    echo "         https://github.com/$REPO/releases/latest: Dixi_<version>_x64-cuda-setup.exe (NVIDIA, 6 GB+),"
    echo "         Dixi_<version>_x64-vulkan-setup.exe (another GPU) or Dixi_<version>_x64-setup.exe (no GPU);"
    echo "         it installs to %LOCALAPPDATA%\\Programs\\$APP_NAME and keeps data in %USERPROFILE%\\voice-dictate."
    exit 2 ;;
  *)
    echo "PROBLEM  unsupported OS: $(uname -s). The app runs on macOS (Apple silicon), Linux (X11) and Windows."
    exit 2 ;;
esac

# --- the app ----------------------------------------------------------------------------------
check_model() {  # label file expected_bytes
  local f="$DATA/models/$2" size
  if [ ! -f "$f" ]; then
    if [ -f "$f.part" ]; then bad "$1 model partly downloaded ($(human_bytes "$(file_bytes "$f.part")") of $(human_bytes "$3"))" "tray menu > Download the models… resumes it, or install.sh"
    else bad "$1 model missing ($2, $(human_bytes "$3"))" "tray menu > Download the models…, or install.sh downloads it"; fi
    return
  fi
  size=$(file_bytes "$f")
  if [ "$size" -eq "$3" ]; then ok "$1 model present ($(human_bytes "$size"))"
  elif [ "$size" -lt "$3" ]; then bad "$1 model incomplete ($(human_bytes "$size") of $(human_bytes "$3"))" "delete $f and download again (tray > Download the models…, or install.sh)"
  else warn "$1 model is $(human_bytes "$size"), expected $(human_bytes "$3") (a different build?)" "fine if you replaced it on purpose; otherwise delete it and run install.sh"; fi
}

# Which build is installed, and which backend the app really uses (from --selftest's "backend").
gpu_checks() {
  local variant; variant=$(installed_variant)
  case "$variant" in
    metal) ok "build: macOS, runs on Metal" ;;
    cuda|vulkan) ok "build: $variant (GPU)" ;;
    cpu)
      ok "build: CPU"
      if [ "$OS" = linux ]; then
        detect_gpu
        [ "$GPU_VARIANT" != cpu ] && info "this machine has $GPU_REASON; the $GPU_VARIANT build would be faster: install.sh --update --gpu $GPU_VARIANT"
      fi ;;
    *) info "build variant unknown (installed before the installer kept track); install.sh --update --gpu cuda|vulkan|cpu records it" ;;
  esac

  if [ "$QUICK" = 1 ]; then info "backend not checked (--quick)"; return; fi
  if [ "$(file_bytes "$DATA/models/$ASR_FILE")" != "$ASR_BYTES" ]; then info "backend checked once the models are present"; return; fi
  local out err="${TMPDIR:-/tmp}/dixi-doctor.$$"
  if [ -s "$DATA/warmup.wav" ] && app_supports --selftest; then out=$(limit 120 "$APP_BIN" --selftest "$DATA/warmup.wav" 2>"$err")
  elif app_supports --clean; then out=$(limit 120 "$APP_BIN" --clean "testing one two three" 2>"$err")
  else info "this build has no --selftest, so the backend cannot be read"; return; fi
  local backend detail; backend=$(selftest_backend "$out"); detail=$(selftest_backend_detail "$out")
  if [ -z "$backend" ]; then
    if grep -qE '"backend" *: *null' <<<"$out"; then info "the app did not say where the models run (no model loaded)"
    elif [ -n "$out" ]; then info "this build does not report its backend (it predates the GPU builds)"
    else warn "the app's self-test failed: $(tail -1 "$err" 2>/dev/null | cut -c1-160)" "run scripts/test.sh; see $DATA/app.log"; fi
    rm -f "$err"; return
  fi
  rm -f "$err"
  local gpu_off=0
  grep -qE '^gpu *= *"Off"' "$DATA/settings.toml" 2>/dev/null && gpu_off=1
  case "$variant:$backend" in
    metal:metal|cpu:cpu|cuda:cuda|vulkan:vulkan|unknown:*) ok "backend: $detail" ;;
    cuda:cpu|vulkan:cpu)
      if [ "$gpu_off" = 1 ]; then info "backend: CPU, because GPU is set to Off in Settings"
      elif [ "$variant" = cuda ]; then warn "the CUDA build is running on the CPU: $detail" "update the NVIDIA driver (the CUDA build needs 525 or later; nvidia-smi shows it), or install the Vulkan build: install.sh --update --gpu vulkan"
      else warn "the Vulkan build is running on the CPU: $detail" "install the Vulkan driver (sudo apt install libvulkan1 mesa-vulkan-drivers; vulkaninfo --summary should list the GPU), or install.sh --update --gpu cpu"; fi ;;
    *) info "backend: $detail (build: $variant)" ;;
  esac
}

app_checks() {
  local ver; ver=$(app_version)
  ok "app installed: $APP_PATH${ver:+ (version $ver)}"
  [ -n "$APP_BIN" ] || bad "app bundle has no executable" "reinstall: install.sh --update"

  if app_running; then ok "app running (tray icon in the menu bar)"
  else
    case "$OS" in
      mac) bad "app not running: nothing listens for the hotkey" "open -a \"$APP_NAME\"" ;;
      *) bad "app not running: nothing listens for the hotkey" "start it: $APP_PATH &" ;;
    esac
  fi

  # data files
  if [ -d "$DATA" ]; then ok "data folder $DATA"; else bad "data folder $DATA missing" "start the app once; it creates it"; fi
  if [ -f "$DATA/settings.toml" ]; then
    if grep -qE '^onboarded *= *true' "$DATA/settings.toml"; then ok "settings.toml present, onboarding done"
    else warn "settings.toml present but onboarding not finished" "open Dixi from the tray and finish the setup screens"; fi
    key=$(sed -nE '/^\[hotkey\]/,/^\[/ s/^key *= *"([^"]*)".*/\1/p' "$DATA/settings.toml" | head -1)
    [ -z "$key" ] && key=$(sed -nE 's/^hotkey *= *\{ *key *= *"([^"]*)".*/\1/p' "$DATA/settings.toml" | head -1)
    mode=$(sed -nE 's/^mode *= *"([^"]*)".*/\1/p' "$DATA/settings.toml" | head -1)
    [ -n "$key$mode" ] && info "hotkey ${key:-default}, mode ${mode:-Hold}"
  else
    warn "settings.toml missing (defaults in use)" "the app writes it when onboarding finishes or a setting changes"
  fi
  if [ -f "$DATA/cleanup_prompt.md" ]; then ok "cleanup_prompt.md present (yours to edit, or use Rules in the app)"
  elif [ -f "$DATA/cleanup_prompt.txt" ]; then info "only the older cleanup_prompt.txt exists; the app copies it to cleanup_prompt.md on first launch (install.sh --migrate does it now)"
  else warn "cleanup_prompt.md missing" "start the app once (it writes the default) or run install.sh"; fi
  [ -f "$DATA/dictionary.txt" ] && ok "dictionary.txt present ($(grep -cvE '^\s*(#|$)' "$DATA/dictionary.txt" 2>/dev/null) terms)" || warn "dictionary.txt missing" "install.sh copies a starter file"
  [ -f "$DATA/corrections.txt" ] && ok "corrections.txt present ($(grep -c -- '->' "$DATA/corrections.txt" 2>/dev/null) learned pairs)" || warn "corrections.txt missing" "install.sh copies an empty one"

  check_model "speech (Cohere Transcribe 2 Nano)" "$ASR_FILE" "$ASR_BYTES"
  check_model "cleanup (Qwen3 4B)" "$LLM_FILE" "$LLM_BYTES"
  gpu_checks

  # permissions and autostart
  case "$OS" in
    mac)
      info "macOS permissions cannot be read from a script. Dixi needs Accessibility (and on some versions Input Monitoring) plus Microphone, in System Settings > Privacy & Security. When Accessibility is missing the tray menu starts with \"Allow Accessibility…\" and the tray tooltip says \"Accessibility needed\"."
      autostart=""
      for p in "$HOME/Library/LaunchAgents/$BUNDLE_ID.plist" "$HOME/Library/LaunchAgents/$APP_NAME.plist"; do
        [ -f "$p" ] && autostart="LaunchAgent $(basename "$p")" && break
      done
      [ -z "$autostart" ] && p=$(grep -l "$APP_NAME.app" "$HOME"/Library/LaunchAgents/*.plist 2>/dev/null | head -1) && [ -n "$p" ] && autostart="LaunchAgent $(basename "$p")"
      if [ -z "$autostart" ]; then
        items=$(osascript -e 'tell application "System Events" to get the name of every login item' 2>/dev/null)
        case ", $items," in *", $APP_NAME,"*) autostart="login item" ;; esac
      fi
      if [ -n "$autostart" ]; then ok "starts at login ($autostart)"
      else warn "does not start at login" "Dixi > Settings > Start at login"; fi ;;
    linux)
      if grep -qil 'dixi' "$HOME"/.config/autostart/*.desktop 2>/dev/null; then ok "starts at login (~/.config/autostart)"
      else warn "does not start at login" "Dixi > Settings > Start at login"; fi
      if command -v pactl >/dev/null && ! pactl list short sources 2>/dev/null | grep -qv monitor; then
        warn "no microphone input found by PulseAudio/PipeWire" "plug in or enable a microphone, then check Settings > Sound > Input"
      fi ;;
  esac

  [ -s "$DATA/app.log" ] && grep -qiE 'error|panic' <(tail -50 "$DATA/app.log") && info "recent errors in $DATA/app.log: $(grep -iE 'error|panic' "$DATA/app.log" | tail -1 | cut -c1-120)"
}

if app_installed; then
  echo "-- Dixi app --"
  app_checks
else
  bad "Dixi is not installed" "install.sh"
fi
[ "$OS" = mac ] && { legacy_hs_module || legacy_agent_file; } && warn "legacy pieces found (Hammerspoon module or server agent of the old version)" "run install.sh --migrate"

# --- settings that fight the hotkey ------------------------------------------------
if [ "$OS" = mac ]; then
  fnuse=$(defaults read com.apple.HIToolbox AppleFnUsageType 2>/dev/null || echo unset)
  [ "$fnuse" = "0" ] && ok "fn key set to Do Nothing" || warn "fn key still has a system action (AppleFnUsageType=$fnuse)" "System Settings > Keyboard > 'Press 🌐 key to' = Do Nothing (install.sh sets it)"
fi
other=$(pgrep -il "wispr|superwhisper|voicein|talon" 2>/dev/null | head -1 | cut -d" " -f2-); [ -n "$other" ] && warn "another dictation tool is running ($other) and may also listen for fn" "quit it while using Dixi"
if [ -s "$DATA/history.jsonl" ]; then
  last=$(history_last)
  [ -n "$last" ] && info "last real dictation: $(printf '%s' "$last" | sed -E 's/.*"ts": ?"([^"]+)".*"text": ?"([^"]{0,60}).*/\1  \2/')"
fi

echo "== $problems problem(s), $warnings warning(s) =="
[ "$problems" -eq 0 ] && exit 0 || exit 1
