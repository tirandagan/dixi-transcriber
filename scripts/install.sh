#!/bin/bash
# dixi-transcriber installer for the Dixi app. Idempotent: every step checks first and prints
# "=" for already done, "+" for done now, "?" for left alone, "!" for a stop.
#   install.sh                    install the app from the latest GitHub release, data files, models; launch it
#   install.sh --update           also replace an installed app that is older than the release
#   install.sh --version 0.2.0    install that release instead of the latest
#   install.sh --gpu cuda|vulkan|cpu  Linux: which build to install. Without it the installer picks
#                                 one (NVIDIA with 6 GB+ -> cuda, another GPU Vulkan can use -> vulkan,
#                                 else cpu) and --update keeps the one installed. macOS is always Metal.
#   install.sh --from-source      build the app from app/ (needs Rust and Node; ~10-20 min, ~5 GB of disk)
#   install.sh --migrate          move from the old Hammerspoon version: stop and remove its server agent
#                                 and Hammerspoon module, convert cleanup_prompt.txt to cleanup_prompt.md;
#                                 dictionary, corrections and history stay. Hammerspoon stays installed.
#   install.sh --purge-legacy     with --migrate: also delete the old version's Python env, server files
#                                 and Hugging Face model copies (~5 GB)
#   install.sh --no-models        skip the model download (the app offers it from the tray)
#   install.sh --no-launch        do not start the app at the end
#   install.sh --keep-fn          do not change the macOS "Press 🌐 key to" setting

set -uo pipefail
. "$(dirname "$0")/common.sh"

UPDATE=0; FROM_SOURCE=0; MIGRATE=0; PURGE=0; MODELS=1; LAUNCH=1; KEEP_FN=0; WANT_VERSION=""; GPU_ARG=""
while [ $# -gt 0 ]; do
  case "$1" in
    --update) UPDATE=1 ;;
    --from-source) FROM_SOURCE=1 ;;
    --migrate) MIGRATE=1 ;;
    --purge-legacy) PURGE=1; MIGRATE=1 ;;
    --no-models) MODELS=0 ;;
    --no-launch) LAUNCH=0 ;;
    --keep-fn) KEEP_FN=1 ;;
    --version) WANT_VERSION="${2#v}"; shift ;;
    --gpu) case "${2:-}" in cuda|vulkan|cpu) GPU_ARG=$2 ;; *) echo "--gpu takes cuda, vulkan or cpu"; exit 2 ;; esac; shift ;;
    -h|--help) sed -n '2,19p' "$0"; exit 0 ;;
    *) echo "unknown option $1"; sed -n '2,19p' "$0"; exit 2 ;;
  esac
  shift
done

step() { printf '\n## %s\n' "$1"; }
did()  { printf '   + %s\n' "$1"; }
skip() { printf '   = %s\n' "$1"; }
left() { printf '   ? %s\n' "$1"; }
die()  { printf '   ! %s\n' "$1"; exit 1; }
export PATH="/opt/homebrew/bin:/usr/local/bin:$HOME/.local/bin:$HOME/.cargo/bin:$PATH"

case "$OS" in
  mac) [ "$(uname -m)" = arm64 ] || [ "$FROM_SOURCE" = 1 ] || die "release builds are for Apple silicon. On an Intel Mac use --from-source." ;;
  linux) [ "$(uname -m)" = x86_64 ] || [ "$FROM_SOURCE" = 1 ] || die "release builds are x86_64 only. On $(uname -m) use --from-source." ;;
  windows) die "Windows is not managed by these scripts. From https://github.com/$REPO/releases/latest run Dixi_<version>_x64-cuda-setup.exe (NVIDIA, 6 GB+), Dixi_<version>_x64-vulkan-setup.exe (another GPU) or Dixi_<version>_x64-setup.exe (no GPU)." ;;
  *) die "unsupported OS $(uname -s)" ;;
esac

TMP=$(mktemp -d); trap 'rm -rf "$TMP"' EXIT

# --- which build ---------------------------------------------------------------------------------
# VARIANT: metal on macOS; cpu, cuda or vulkan on Linux (--gpu, else the installed one on --update,
# else detected). INSTALLED_VARIANT is what is on disk now.
INSTALLED_VARIANT=unknown; app_installed && INSTALLED_VARIANT=$(installed_variant)
choose_variant() {
  step "GPU build"
  if [ "$OS" = mac ]; then
    VARIANT=metal
    [ -n "$GPU_ARG" ] && left "--gpu $GPU_ARG ignored: macOS builds always use Metal" || skip "Metal (every macOS build)"
  elif [ -n "$GPU_ARG" ]; then
    VARIANT=$GPU_ARG; did "$VARIANT build (--gpu $GPU_ARG)"
  elif app_installed && [ "$INSTALLED_VARIANT" != unknown ]; then
    VARIANT=$INSTALLED_VARIANT; skip "keeping the $VARIANT build that is installed (--gpu cuda|vulkan|cpu changes it)"
  else
    detect_gpu; VARIANT=$GPU_VARIANT; did "$VARIANT build: $GPU_REASON (--gpu cuda|vulkan|cpu overrides)"
  fi
}
choose_variant

# --- release lookup ---------------------------------------------------------------------------
# Sets REL_TAG, REL_VERSION, REL_ASSET (asset name for this OS and variant; asset_name() is in
# common.sh). A release without the GPU asset falls back to the CPU one and sets VARIANT=cpu.
# Returns 1 when there is no release.
resolve_release() {
  local names=""
  if command -v gh >/dev/null && gh auth status >/dev/null 2>&1; then
    local out; out=$(gh release view ${WANT_VERSION:+"v$WANT_VERSION"} --repo "$REPO" --json tagName,assets -q '.tagName, .assets[].name' 2>/dev/null) || return 1
    REL_TAG=$(printf '%s\n' "$out" | head -1); names=$(printf '%s\n' "$out" | tail -n +2)
  else
    local url="https://api.github.com/repos/$REPO/releases/latest"
    [ -n "$WANT_VERSION" ] && url="https://api.github.com/repos/$REPO/releases/tags/v$WANT_VERSION"
    local json; json=$(curl -sfL -m 20 "$url") || return 1
    REL_TAG=$(printf '%s' "$json" | sed -nE 's/^ *"tag_name": *"([^"]+)".*/\1/p' | head -1)
    names=$(printf '%s' "$json" | sed -nE 's/^ *"name": *"([^"]+\.(dmg|AppImage|exe|deb|msi))".*/\1/p')
  fi
  [ -n "$REL_TAG" ] || return 1
  REL_VERSION=${REL_TAG#v}
  REL_ASSET=$(asset_name "$REL_VERSION" "$VARIANT")
  if [ "$VARIANT" = cuda ] || [ "$VARIANT" = vulkan ]; then
    if ! grep -qxF "$REL_ASSET" <<<"$names" && grep -qxF "$(asset_name "$REL_VERSION" cpu)" <<<"$names"; then
      left "release $REL_TAG has no $VARIANT build; installing the CPU build instead"
      VARIANT=cpu; REL_ASSET=$(asset_name "$REL_VERSION" cpu)
    fi
  fi
  if ! grep -qxF "$REL_ASSET" <<<"$names"; then
    printf '   ! release %s has no %s. Assets: %s\n' "$REL_TAG" "$REL_ASSET" "$(printf '%s ' $names)"
    return 1
  fi
}
download_asset() {  # -> path of the downloaded file
  local dest="$TMP/$REL_ASSET"
  if command -v gh >/dev/null && gh auth status >/dev/null 2>&1; then
    gh release download "$REL_TAG" --repo "$REPO" -p "$REL_ASSET" -D "$TMP" --clobber >/dev/null 2>&1 || return 1
  else
    curl -fL --progress-bar -o "$dest" "https://github.com/$REPO/releases/download/$REL_TAG/$REL_ASSET" || return 1
  fi
  echo "$dest"
}

quit_app() {
  app_running || return 0
  case "$OS" in
    mac) osascript -e "quit app \"$APP_NAME\"" >/dev/null 2>&1 ;;
    linux) pkill -f '(^|/)dixi([_.][^ /]*\.AppImage)?( |$)' ;;
  esac
  for _ in $(seq 1 20); do app_running || return 0; sleep 0.5; done
  pkill -f "$APP_NAME.app/Contents/MacOS/" 2>/dev/null; sleep 1
}

# macOS ties a permission grant to the signature of the build it was granted to. Builds are
# ad-hoc signed, so an older copy's Accessibility, Input Monitoring and Microphone entries show as
# on for the new one yet do nothing. Every install therefore removes the old app, its login item
# and those entries, and the new version asks for them again on first launch.
remove_old_mac_app() {
  quit_app
  local plist
  for plist in "$HOME/Library/LaunchAgents/$BUNDLE_ID.plist" "$HOME/Library/LaunchAgents/$APP_NAME.plist"; do
    [ -f "$plist" ] || continue
    launchctl bootout "gui/$(id -u)" "$plist" >/dev/null 2>&1
    rm -f "$plist" && did "removed the login item $(basename "$plist")"
  done
  local old
  for old in "/Applications/$APP_NAME.app" "$HOME/Applications/$APP_NAME.app"; do
    [ -d "$old" ] || continue
    rm -rf "$old" && did "removed the old app at $old"
  done
  local service reset=""
  for service in Accessibility ListenEvent Microphone; do
    tccutil reset "$service" "$BUNDLE_ID" >/dev/null 2>&1 && reset="$reset${reset:+, }$service"
  done
  [ -n "$reset" ] && did "cleared the old permission entries ($reset); the new version asks again"
  return 0
}

place_mac_app() {  # source .app
  local dest="/Applications/$APP_NAME.app"
  [ -w /Applications ] || dest="$HOME/Applications/$APP_NAME.app"
  mkdir -p "$(dirname "$dest")"
  remove_old_mac_app
  ditto "$1" "$dest" || die "could not copy the app to $dest"
  # Builds are not notarized yet: without this Gatekeeper refuses to open a downloaded copy.
  xattr -dr com.apple.quarantine "$dest" 2>/dev/null
  APP_PATH="$dest"
  did "installed $dest"
}
place_linux_app() {  # source AppImage, version
  mkdir -p "$HOME/.local/bin"
  quit_app
  install -m 755 "$1" "$HOME/.local/bin/dixi" || die "could not copy to ~/.local/bin"
  APP_PATH="$HOME/.local/bin/dixi"; APP_BIN="$APP_PATH"
  remember_build "$VARIANT" "$2"
  did "installed $APP_PATH ($VARIANT build)"
  if [ "$VARIANT" = cuda ] && ! nvidia-smi >/dev/null 2>&1; then
    left "the CUDA build needs the NVIDIA driver (nvidia-smi does not answer); until then Dixi runs on the CPU"
  elif [ "$VARIANT" = vulkan ] && ! has_lib 'libvulkan\.so\.1'; then
    left "the Vulkan build needs the Vulkan loader: sudo apt install libvulkan1 mesa-vulkan-drivers; until then Dixi runs on the CPU"
  fi
  if ! has_lib 'libfuse\.so\.2'; then
    left "AppImages need FUSE 2: sudo apt install libfuse2 (Ubuntu 22.04: libfuse2; 24.04: libfuse2t64)"
  fi
}

# --- 1. the app ---------------------------------------------------------------------------------
step "Dixi app"
if [ "$FROM_SOURCE" = 1 ]; then
  command -v cargo >/dev/null || die "Rust is missing. Install it with: curl https://sh.rustup.rs -sSf | sh   (~1.5 GB), then rerun."
  command -v npm >/dev/null || die "Node.js is missing. Install Node 20 or newer (brew install node, or your package manager), then rerun."
  if [ "$OS" = linux ]; then
    missing=""; for p in libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf libasound2-dev cmake; do
      dpkg -s "$p" >/dev/null 2>&1 || missing="$missing $p"; done
    [ -z "$missing" ] || die "build packages missing: sudo apt install$missing"
  fi
  [ "$OS" = mac ] && ! xcode-select -p >/dev/null 2>&1 && die "Xcode command line tools missing: xcode-select --install"
  # A GPU build needs its SDK. Asked for with --gpu, a missing SDK stops the install; picked
  # automatically, it falls back to the CPU build.
  need=""
  case "$VARIANT" in
    cuda) command -v nvcc >/dev/null || need="the CUDA toolkit (nvcc, from developer.nvidia.com/cuda-downloads)" ;;
    vulkan) { command -v glslc >/dev/null && dpkg -s libvulkan-dev >/dev/null 2>&1; } || need="sudo apt install libvulkan-dev glslc" ;;
  esac
  if [ -n "$need" ]; then
    [ -n "$GPU_ARG" ] && die "the $VARIANT build needs $need, or use --gpu cpu"
    left "building the CPU build: the $VARIANT build needs $need"; VARIANT=cpu
  fi
  features=""; case "$VARIANT" in cuda|vulkan) features="--features gpu-$VARIANT" ;; esac
  echo "   building from source${features:+ ($VARIANT)}: node_modules ~250 MB, build output ~4 GB in app/src-tauri/target,"
  echo "   first build 10-20 minutes (it compiles llama.cpp and the speech model runtime)."
  ( cd "$SKILL_DIR/app" && npm ci && npm run tauri build -- $features ) || die "build failed (output above)"
  src_version=$(sed -nE 's/^version = "([^"]+)".*/\1/p' "$SKILL_DIR/app/src-tauri/Cargo.toml" | head -1)
  case "$OS" in
    mac) built=$(ls -d "$SKILL_DIR"/app/src-tauri/target/release/bundle/macos/*.app 2>/dev/null | head -1)
         [ -n "$built" ] || die "build finished but no .app in app/src-tauri/target/release/bundle/macos"
         place_mac_app "$built" ;;
    linux) built=$(ls -t "$SKILL_DIR"/app/src-tauri/target/release/bundle/appimage/*.AppImage 2>/dev/null | head -1)
         [ -n "$built" ] || die "build finished but no AppImage in app/src-tauri/target/release/bundle/appimage"
         place_linux_app "$built" "$src_version" ;;
  esac
else
  installed_ver=""; app_installed && installed_ver=$(app_version)
  variant_change=0
  [ "$OS" = linux ] && [ -n "$GPU_ARG" ] && [ "$GPU_ARG" != "$INSTALLED_VARIANT" ] && variant_change=1
  if app_installed && [ "$UPDATE" = 0 ] && [ -z "$WANT_VERSION" ] && [ "$variant_change" = 0 ]; then
    skip "app installed at $APP_PATH${installed_ver:+ (version $installed_ver)}; --update checks for a newer release"
  elif ! resolve_release; then
    if app_installed; then left "no release found on github.com/$REPO; kept the installed app"
    else
      printf '   ! no Dixi release found on github.com/%s yet.\n' "$REPO"
      printf '     Build it here with: install.sh --from-source   (needs Rust + Node, 10-20 min)\n'
      # --migrate / --no-launch runs are about the data and the old version's pieces: carry on without the app.
      if [ "$MIGRATE" = 1 ] || [ "$LAUNCH" = 0 ]; then left "continuing without the app (install it later with a release or --from-source)"
      else exit 1; fi
    fi
  elif app_installed && [ "$installed_ver" = "$REL_VERSION" ] && { [ "$OS" = mac ] || [ "$VARIANT" = "$INSTALLED_VARIANT" ]; }; then
    skip "app $installed_ver is the release version${VARIANT:+ ($VARIANT build)}"
  elif app_installed && [ -z "$WANT_VERSION" ] && [ "$variant_change" = 0 ] && [ -n "$installed_ver" ] && version_newer "$installed_ver" "$REL_VERSION"; then
    skip "app $installed_ver is newer than the release $REL_VERSION; kept (--version $REL_VERSION installs the release)"
  else
    echo "   downloading $REL_ASSET ($REL_TAG)..."
    file=$(download_asset) || die "download failed: https://github.com/$REPO/releases/download/$REL_TAG/$REL_ASSET"
    case "$OS" in
      mac)
        mnt="$TMP/mnt"; mkdir -p "$mnt"
        hdiutil attach -nobrowse -readonly -mountpoint "$mnt" "$file" >/dev/null || die "could not open $REL_ASSET"
        src=$(ls -d "$mnt"/*.app 2>/dev/null | head -1)
        [ -n "$src" ] || { hdiutil detach "$mnt" >/dev/null; die "no .app inside $REL_ASSET"; }
        place_mac_app "$src"
        hdiutil detach "$mnt" >/dev/null 2>&1 ;;
      linux) place_linux_app "$file" "$REL_VERSION" ;;
    esac
    [ -n "$installed_ver" ] && did "updated $installed_ver -> $REL_VERSION"
    [ "$OS" = linux ] && [ "$INSTALLED_VARIANT" != unknown ] && [ "$INSTALLED_VARIANT" != "$VARIANT" ] && did "switched the $INSTALLED_VARIANT build for the $VARIANT build"
  fi
fi
# Re-detect so later steps see the binary
. "$SKILL_DIR/scripts/common.sh"

# --- 2. migrate from the old Hammerspoon version ------------------------------------------------
step "Old Hammerspoon version"
purge_paths() {  # what --purge-legacy deletes, one path per line, only those that exist
  local f
  for f in .venv server.py dictate_llm.py eval_cleanup.py server.log; do [ -e "$DATA/$f" ] && echo "$DATA/$f"; done
  for f in models--CohereLabs--cohere-transcribe-2.0-nano models--mlx-community--Qwen3-4B-Instruct-2507-4bit; do
    [ -d "$HOME/.cache/huggingface/hub/$f" ] && echo "$HOME/.cache/huggingface/hub/$f"
  done
}
if [ "$OS" != mac ] || { ! legacy_installed && [ -z "$(purge_paths)" ]; }; then
  skip "no old version found"
elif [ "$MIGRATE" = 0 ]; then
  if legacy_installed; then left "old Hammerspoon version found and left alone. install.sh --migrate removes it (dictionary, corrections and history stay)."
  else left "only the old Python environment is left ($DATA/.venv, ~2 GB); install.sh --purge-legacy deletes it"; fi
else
  if legacy_agent_loaded; then
    launchctl bootout "gui/$UID_NUM/$LEGACY_LABEL" 2>/dev/null
    for _ in $(seq 1 20); do legacy_agent_loaded || break; sleep 0.5; done
    did "stopped the server agent $LEGACY_LABEL"
  else skip "server agent not running"; fi
  if legacy_agent_file; then rm -f "$LEGACY_PLIST"; did "removed $LEGACY_PLIST"; else skip "no server LaunchAgent plist"; fi

  hs_changed=0
  if legacy_hs_module; then
    mv "$HS_DIR/voice-dictate.lua" "$HS_DIR/voice-dictate.lua.bak"; did "moved ~/.hammerspoon/voice-dictate.lua to voice-dictate.lua.bak"
    hs_changed=1
  else skip "no Hammerspoon module"; fi
  if legacy_hs_required; then
    [ -f "$HS_DIR/init.lua.bak" ] || cp "$HS_DIR/init.lua" "$HS_DIR/init.lua.bak"
    sed -i '' '/require("voice-dictate")/d' "$HS_DIR/init.lua"
    did "removed require(\"voice-dictate\") from ~/.hammerspoon/init.lua (copy in init.lua.bak); Hammerspoon stays installed"
    hs_changed=1
  else skip "init.lua does not load voice-dictate"; fi
  # A running Hammerspoon keeps the module in memory until it reloads its config.
  if [ "$hs_changed" = 1 ] && pgrep -xq Hammerspoon; then
    hs=$(command -v hs || echo /opt/homebrew/bin/hs)
    if [ -x "$hs" ] && "$hs" -c 'hs.reload()' >/dev/null 2>&1; then did "reloaded Hammerspoon (fn is free for the app)"
    else left "Hammerspoon is running: reload its config or quit it so it lets go of fn"; fi
  fi

  if [ "$PURGE" = 1 ]; then
    purge_paths | while IFS= read -r p; do rm -rf "$p" && did "deleted $p"; done
  else
    [ -n "$(purge_paths)" ] && left "kept the old Python env, server files and models; --purge-legacy deletes them (~5 GB)"
  fi
fi

# --- 3. data files --------------------------------------------------------------------------------
step "Data files in $DATA"
mkdir -p "$DATA/models"
if [ -f "$DATA/cleanup_prompt.md" ]; then skip "cleanup_prompt.md present (yours to edit)"
elif [ -f "$DATA/cleanup_prompt.txt" ]; then cp "$DATA/cleanup_prompt.txt" "$DATA/cleanup_prompt.md"; did "copied your cleanup_prompt.txt to cleanup_prompt.md (the app reads the .md)"
else cp "$ASSETS/cleanup_prompt.txt" "$DATA/cleanup_prompt.md"; did "installed default cleanup_prompt.md"; fi
for f in dictionary.txt corrections.txt; do
  if [ -f "$DATA/$f" ]; then skip "$f present (yours to edit)"; else cp "$ASSETS/$f" "$DATA/$f"; did "installed starter $f"; fi
done
[ -f "$DATA/history.jsonl" ] && skip "history.jsonl kept ($(history_count) dictations)"
if [ ! -s "$DATA/warmup.wav" ] && [ "$OS" = mac ]; then
  say -o "$DATA/warmup.wav" --file-format=WAVE --data-format=LEI16@16000 "Please refactor the login handler and add unit tests." 2>/dev/null \
    && did "generated warmup.wav test clip"
fi

# --- 4. models -------------------------------------------------------------------------------------
step "Models in $DATA/models"
fetch_model() {  # file bytes url
  local f="$DATA/models/$1"
  if [ -f "$f" ] && [ "$(file_bytes "$f")" -eq "$2" ]; then skip "$1 present ($(human_bytes "$2"))"; return 0; fi
  [ -f "$f" ] && mv "$f" "$f.part"   # wrong size: resume it as a partial download
  echo "   downloading $1 ($(human_bytes "$2"))..."
  curl -fL --retry 3 -C - --progress-bar -o "$f.part" "$3" || { printf '   ! download of %s failed; rerun to resume\n' "$1"; return 1; }
  [ "$(file_bytes "$f.part")" -eq "$2" ] || { printf '   ! %s has the wrong size; delete %s.part and rerun\n' "$1" "$f"; return 1; }
  mv "$f.part" "$f"; did "downloaded $1"
}
if [ "$MODELS" = 0 ]; then skip "skipped (--no-models); the app offers Download models… in its tray menu"
else
  fetch_model "$ASR_FILE" "$ASR_BYTES" "$ASR_URL"
  fetch_model "$LLM_FILE" "$LLM_BYTES" "$LLM_URL"
fi

# --- 5. macOS fn key ---------------------------------------------------------------------------------
if [ "$OS" = mac ]; then
  step "macOS fn key"
  if [ "$KEEP_FN" = 1 ]; then skip "left the fn key setting alone (--keep-fn)"
  elif [ "$(defaults read com.apple.HIToolbox AppleFnUsageType 2>/dev/null)" = "0" ]; then skip "fn key already set to Do Nothing"
  else defaults write com.apple.HIToolbox AppleFnUsageType -int 0 && did "set 'Press 🌐 key to' = Do Nothing (log out and in if fn still opens the emoji picker)"; fi
fi

# --- 6. launch --------------------------------------------------------------------------------------
step "Start the app"
if ! app_installed; then left "app not installed; nothing to start"
elif app_running; then skip "app already running"
elif [ "$LAUNCH" = 0 ]; then skip "not started (--no-launch)"
elif [ "$OS" = mac ] && { legacy_hs_module || legacy_hs_required; }; then left "not started: the old Hammerspoon module would answer fn too. Run install.sh --migrate first."
else
  case "$OS" in
    mac) open -a "$APP_PATH" ;;
    linux) nohup "$APP_PATH" >/dev/null 2>&1 & ;;
  esac
  for _ in $(seq 1 20); do app_running && break; sleep 0.5; done
  app_running && did "started Dixi (tray icon in the menu bar; first launch opens the setup window)" || left "the app did not stay up; see $DATA/app.log"
fi

step "Manual steps a script cannot do"
case "$OS" in
  mac)
    echo "   1. System Settings > Privacy & Security > Accessibility: turn on Dixi"
    echo "      (some macOS versions list it under Input Monitoring as well). The setup window links there."
    echo "   2. Allow Microphone access when macOS asks on the first dictation." ;;
  linux)
    [ "${XDG_SESSION_TYPE:-}" = wayland ] && echo "   - Wayland session: the hotkey and auto-paste are best effort; log in with X11 for reliable use."
    echo "   - The default hotkey is Right Ctrl (change it in Settings)." ;;
esac
other=$(pgrep -il "wispr|superwhisper|voicein|talon" 2>/dev/null | head -1 | cut -d" " -f2-); [ -n "$other" ] && echo "   - Quit $other: it also listens for the dictation key"
echo
echo "Done. Run scripts/test.sh to verify, then hold the hotkey and speak."
