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
    *) if [ "$APP_PATH" = /usr/bin/dixi ]; then dpkg-query -W -f='${Version}' dixi 2>/dev/null
       elif [ "$APP_PATH" = "$HOME/.local/bin/dixi" ] && [ -f "$BUILD_FILE" ]; then build_field version
       else basename "$APP_PATH" | sed -nE 's/.*_([0-9][0-9.]*)_.*/\1/p'; fi ;;
  esac
}

# --- GPU build variants -------------------------------------------------------------------------
# macOS builds always use Metal. Linux and Windows releases come in three variants: cpu (the
# default), cuda (NVIDIA, 6 GB or more of video memory) and vulkan (any other GPU). The variant
# is in the asset's file name only; release.yml's publish job checks these exact names.
asset_name() {  # version [variant]
  local suffix=""
  case "${2:-cpu}" in cuda|vulkan) suffix="-$2" ;; esac
  case "$OS" in
    mac) echo "Dixi_${1}_aarch64.dmg" ;;
    linux) echo "Dixi_${1}_amd64${suffix}.AppImage" ;;
    windows) echo "Dixi_${1}_x64${suffix}-setup.exe" ;;
  esac
}

# True when version $1 is newer than $2 (0.10.0 > 0.9.1).
version_newer() { [ "$1" != "$2" ] && [ "$(printf '%s\n%s\n' "$1" "$2" | sort -V | tail -1)" = "$1" ]; }

# install.sh remembers which variant it installed, so --update keeps it.
BUILD_FILE="$DATA/installed-build.txt"
build_field() { sed -nE "s/^$1=//p" "$BUILD_FILE" 2>/dev/null | head -1; }
remember_build() {  # variant version
  mkdir -p "$DATA" && printf 'variant=%s\nversion=%s\n' "$1" "$2" > "$BUILD_FILE"
}
# metal | cpu | cuda | vulkan | unknown
installed_variant() {
  local v
  case "$OS" in
    mac) echo metal ;;
    linux)
      if [ "$APP_PATH" = /usr/bin/dixi ]; then echo cpu; return; fi   # the .deb is the CPU build
      v=$(build_field variant)
      case "$v" in cpu|cuda|vulkan) echo "$v" ;; *) echo unknown ;; esac ;;
    *) echo unknown ;;
  esac
}

# A "6 GB" card reports about 6144 MiB, less what the driver keeps back.
NVIDIA_MIN_MIB=5800
# stdin: `nvidia-smi --query-gpu=name,memory.total --format=csv,noheader,nounits`, one GPU per
# line ("NVIDIA GeForce RTX 4070, 12282"). Prints the largest memory in MiB, 0 when none.
nvidia_max_mib() {
  awk -F', *' '{ v = $NF; gsub(/[^0-9]/, "", v); if (v + 0 > m) m = v + 0 } END { print m + 0 }'
}
# stdin: `vulkaninfo --summary`. True when it lists a real GPU (not the llvmpipe software device).
# The has_* checks read all their input (no grep -q): under install.sh's pipefail, a grep that quits
# at the first match kills the writer with SIGPIPE and the whole check reads as false.
vulkan_summary_has_gpu() {
  grep -E 'deviceType *= *PHYSICAL_DEVICE_TYPE_(DISCRETE|INTEGRATED)_GPU' >/dev/null
}
# The shared libraries the loader knows: has_lib 'libvulkan\.so\.1'
has_lib() { ldconfig -p 2>/dev/null | grep "$1" >/dev/null; }
# stdin: `lspci`. Prints the first real display adapter (virtual-machine and server BMC adapters
# do not count); nothing when there is none.
lspci_gpu() {
  grep -E 'VGA compatible controller|3D controller|Display controller' \
    | grep -viE 'VMware|QXL|Virtio|Cirrus|Bochs|Hyper-V|VirtualBox|ASPEED|Matrox|llvmpipe' \
    | head -1 | sed -E 's/^[^:]*: *[^:]*: *//'
}
# The ladder: NVIDIA with enough memory -> cuda; any GPU Vulkan can use -> vulkan; else cpu.
pick_gpu_variant() {  # nvidia_mib vulkan_ok(yes|no)
  if [ "${1:-0}" -ge "$NVIDIA_MIN_MIB" ]; then echo cuda
  elif [ "$2" = yes ]; then echo vulkan
  else echo cpu; fi
}
# Linux: sets GPU_VARIANT and GPU_REASON (plain words for the installer's output).
detect_gpu() {
  local smi="" mib=0 name="" vk=no
  if command -v nvidia-smi >/dev/null 2>&1; then
    smi=$(nvidia-smi --query-gpu=name,memory.total --format=csv,noheader,nounits 2>/dev/null)
    mib=$(printf '%s\n' "$smi" | nvidia_max_mib)
    name=$(printf '%s\n' "$smi" | head -1 | sed -E 's/, *[0-9]+ *$//')
  fi
  if command -v vulkaninfo >/dev/null 2>&1; then
    vulkaninfo --summary 2>/dev/null | vulkan_summary_has_gpu && vk=yes
    [ -z "$name" ] && name=$(vulkaninfo --summary 2>/dev/null | sed -nE 's/^ *deviceName *= *//p' | head -1)
  elif command -v lspci >/dev/null 2>&1; then
    local adapter; adapter=$(lspci 2>/dev/null | lspci_gpu)
    [ -z "$name" ] && name=$adapter
    [ -n "$adapter" ] && has_lib 'libvulkan\.so\.1' && vk=yes
  fi
  GPU_VARIANT=$(pick_gpu_variant "$mib" "$vk")
  case "$GPU_VARIANT" in
    cuda) GPU_REASON="$name with $(((mib + 512) / 1024)) GB of video memory" ;;
    vulkan) if [ "$mib" -gt 0 ]; then GPU_REASON="$name has $(((mib + 512) / 1024)) GB of video memory, under the 6 GB the CUDA build wants"
            else GPU_REASON="${name:-a GPU} that Vulkan can use"; fi ;;
    cpu) if [ -n "$name" ]; then GPU_REASON="$name found, but no Vulkan driver (sudo apt install mesa-vulkan-drivers libvulkan1 for the Vulkan build)"
         else GPU_REASON="no GPU found"; fi ;;
  esac
}

# Reading `dixi --selftest` / `dixi --clean` JSON: the "backend" value and the words around it.
selftest_backend() {  # json -> metal | cuda | vulkan | cpu | (empty)
  printf '%s' "$1" | tr -d '\n' | sed -nE 's/.*"backend" *: *(\{[^}]*\}|"[^"]*").*/\1/p' \
    | grep -oiE 'metal|cuda|vulkan|cpu' | head -1 | tr '[:upper:]' '[:lower:]'
}
# The app prints "backend":"Cuda","device":"NVIDIA GeForce RTX 4070","backend_detail":"..." (cli.rs);
# the detail reads "CUDA · NVIDIA GeForce RTX 4070", with the reason after it when a GPU build fell
# back to the CPU. An object or a free-text "backend" value is printed as it is.
selftest_field() {  # json key -> the key's string value (empty for null or missing)
  printf '%s' "$1" | tr -d '\n' | sed -nE "s/.*\"$2\" *: *\"([^\"]*)\".*/\1/p"
}
selftest_backend_detail() {  # json -> the backend value as plain text
  local b; b=$(selftest_field "$1" backend)
  case "$b" in
    Metal|Cuda|Vulkan|Cpu)
      case "$b" in Cuda) b=CUDA ;; Cpu) b=CPU ;; esac
      local device reason
      device=$(selftest_field "$1" device); reason=$(selftest_field "$1" backend_detail)
      printf '%s%s%s\n' "$b" "${device:+ · $device}" "${reason:+ · $reason}" ;;
    *)
      printf '%s' "$1" | tr -d '\n' | sed -nE 's/.*"backend" *: *(\{[^}]*\}|"[^"]*").*/\1/p' \
        | sed -E 's/"[a-z_]+" *: *//g; s/[{}"]//g; s/ *, */ · /g' ;;
  esac
}

# Run a command with a time limit (macOS has no timeout(1) by default).
limit() { local s=$1; shift; perl -e 'alarm shift; exec @ARGV' "$s" "$@"; }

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
# The binary stores the command names without their dashes, so look for the bare word.
app_supports() { [ -n "$APP_BIN" ] && LC_ALL=C grep -aq -- "${1#--}" "$APP_BIN" 2>/dev/null; }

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
