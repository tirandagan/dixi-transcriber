#!/bin/bash
# Unit tests for the decisions in common.sh and install.sh: release asset names, the GPU build
# ladder, the parsers for nvidia-smi, vulkaninfo, lspci and --selftest output, and the remembered
# build. Touches nothing outside a temporary folder. Exit 0 when every case passes.

. "$(dirname "$0")/common.sh"
fails=0; n=0
eq() {  # label got want
  n=$((n+1))
  if [ "$2" = "$3" ]; then printf 'ok    %s\n' "$1"
  else printf 'FAIL  %s\n      got:  %s\n      want: %s\n' "$1" "$2" "$3"; fails=$((fails+1)); fi
}
TMP=$(mktemp -d); trap 'rm -rf "$TMP"' EXIT

# --- asset names: must match release.yml's publish check --------------------------------------
real_os=$OS
OS=mac;     eq "mac asset"           "$(asset_name 0.2.0)"         "Dixi_0.2.0_aarch64.dmg"
            eq "mac ignores variant" "$(asset_name 0.2.0 cuda)"    "Dixi_0.2.0_aarch64.dmg"
OS=linux;   eq "linux cpu"           "$(asset_name 0.2.0)"         "Dixi_0.2.0_amd64.AppImage"
            eq "linux cpu explicit"  "$(asset_name 0.2.0 cpu)"     "Dixi_0.2.0_amd64.AppImage"
            eq "linux cuda"          "$(asset_name 0.2.0 cuda)"    "Dixi_0.2.0_amd64-cuda.AppImage"
            eq "linux vulkan"        "$(asset_name 0.2.0 vulkan)"  "Dixi_0.2.0_amd64-vulkan.AppImage"
OS=windows; eq "windows cpu"         "$(asset_name 0.2.0)"         "Dixi_0.2.0_x64-setup.exe"
            eq "windows cuda"        "$(asset_name 0.2.0 cuda)"    "Dixi_0.2.0_x64-cuda-setup.exe"
            eq "windows vulkan"      "$(asset_name 0.2.0 vulkan)"  "Dixi_0.2.0_x64-vulkan-setup.exe"
OS=$real_os

# --- the ladder -------------------------------------------------------------------------------
eq "12 GB NVIDIA -> cuda"            "$(pick_gpu_variant 12282 yes)" cuda
eq "6 GB NVIDIA -> cuda"             "$(pick_gpu_variant 6144 yes)"  cuda
eq "6 GB NVIDIA, no vulkan -> cuda"  "$(pick_gpu_variant 6144 no)"   cuda
eq "4 GB NVIDIA -> vulkan"           "$(pick_gpu_variant 4096 yes)"  vulkan
eq "4 GB NVIDIA, no vulkan -> cpu"   "$(pick_gpu_variant 4096 no)"   cpu
eq "AMD or Intel -> vulkan"          "$(pick_gpu_variant 0 yes)"     vulkan
eq "no GPU -> cpu"                   "$(pick_gpu_variant 0 no)"      cpu
eq "empty memory -> cpu"             "$(pick_gpu_variant "" no)"     cpu

# --- nvidia-smi ---------------------------------------------------------------------------------
eq "one card"   "$(printf 'NVIDIA GeForce RTX 4070, 12282\n' | nvidia_max_mib)" 12282
eq "two cards"  "$(printf 'NVIDIA GeForce GTX 1650, 4096\nNVIDIA RTX A4000, 16376\n' | nvidia_max_mib)" 16376
eq "no output"  "$(printf '' | nvidia_max_mib)" 0
eq "driver error text" "$(printf 'NVIDIA-SMI has failed because it could not communicate with the NVIDIA driver.\n' | nvidia_max_mib)" 0

# --- vulkaninfo --summary -----------------------------------------------------------------------
vk_discrete='GPU0:
	apiVersion         = 1.3.277
	deviceType         = PHYSICAL_DEVICE_TYPE_DISCRETE_GPU
	deviceName         = AMD Radeon RX 7600 (RADV NAVI33)
GPU1:
	deviceType         = PHYSICAL_DEVICE_TYPE_CPU
	deviceName         = llvmpipe (LLVM 17.0.6, 256 bits)'
vk_integrated='	deviceType         = PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU
	deviceName         = Intel(R) Graphics (RPL-P)'
vk_soft='	deviceType         = PHYSICAL_DEVICE_TYPE_CPU
	deviceName         = llvmpipe (LLVM 17.0.6, 256 bits)'
printf '%s\n' "$vk_discrete"   | vulkan_summary_has_gpu && r=yes || r=no; eq "vulkan discrete"  $r yes
printf '%s\n' "$vk_integrated" | vulkan_summary_has_gpu && r=yes || r=no; eq "vulkan integrated" $r yes
printf '%s\n' "$vk_soft"       | vulkan_summary_has_gpu && r=yes || r=no; eq "vulkan llvmpipe only" $r no
# install.sh runs with pipefail: a match early in a long output must still count.
(set -o pipefail; { printf '%s\n' "$vk_discrete"; seq 1 200000; } | vulkan_summary_has_gpu) && r=yes || r=no
eq "vulkan match before more output, pipefail" $r yes

# --- lspci --------------------------------------------------------------------------------------
eq "lspci AMD" "$(printf '00:02.0 Host bridge: Intel Corporation Device\n03:00.0 VGA compatible controller: Advanced Micro Devices, Inc. [AMD/ATI] Navi 33 [Radeon RX 7600]\n' | lspci_gpu)" \
  "Advanced Micro Devices, Inc. [AMD/ATI] Navi 33 [Radeon RX 7600]"
eq "lspci NVIDIA 3D" "$(printf '01:00.0 3D controller: NVIDIA Corporation GA107M [GeForce RTX 3050 Mobile]\n' | lspci_gpu)" \
  "NVIDIA Corporation GA107M [GeForce RTX 3050 Mobile]"
eq "lspci VM only"  "$(printf '00:0f.0 VGA compatible controller: VMware SVGA II Adapter\n' | lspci_gpu)" ""
eq "lspci BMC only" "$(printf '02:00.0 VGA compatible controller: ASPEED Technology, Inc. ASPEED Graphics Family\n' | lspci_gpu)" ""

# --- --selftest / --clean JSON ------------------------------------------------------------------
eq "backend string"    "$(selftest_backend '{"raw":"a","backend":"Cuda","asr_ms":40}')" cuda
eq "backend object"    "$(selftest_backend '{"raw":"a","backend":{"kind":"Vulkan","device":"AMD Radeon RX 7600"}}')" vulkan
eq "backend cpu"       "$(selftest_backend '{"backend":"Cpu (CUDA: driver too old)"}')" cpu
eq "no backend"        "$(selftest_backend '{"raw":"a","text":"cuda"}')" ""
eq "metal spaced"      "$(selftest_backend '{"raw": "a", "backend": "Metal · Apple M5 Pro"}')" metal
eq "detail string"     "$(selftest_backend_detail '{"backend":"Metal · Apple M5 Pro"}')" "Metal · Apple M5 Pro"
eq "detail object"     "$(selftest_backend_detail '{"backend":{"kind":"Cpu","reason":"no Vulkan device"}}')" "Cpu · no Vulkan device"
# What cli.rs prints (serde_json sorts the keys).
app_gpu='{"asr_ms":38,"backend":"Cuda","backend_detail":null,"clean_ms":210,"device":"NVIDIA GeForce RTX 4070","fallback":null,"raw":"a","text":"A."}'
app_cpu='{"asr_ms":74,"backend":"Cpu","backend_detail":"GPU turned off in Settings","clean_ms":933,"device":"Apple M5 Pro","raw":"a"}'
app_none='{"backend":null,"backend_detail":null,"device":null,"raw":"a"}'
eq "app json backend"  "$(selftest_backend "$app_gpu")" cuda
eq "app json detail"   "$(selftest_backend_detail "$app_gpu")" "CUDA · NVIDIA GeForce RTX 4070"
eq "app json fallback" "$(selftest_backend "$app_cpu")" cpu
eq "app json reason"   "$(selftest_backend_detail "$app_cpu")" "CPU · Apple M5 Pro · GPU turned off in Settings"
eq "app json null"     "$(selftest_backend "$app_none")" ""

# --- the remembered build ---------------------------------------------------------------------
DATA="$TMP/data"; BUILD_FILE="$DATA/installed-build.txt"
OS=linux; APP_PATH="$HOME/.local/bin/dixi"
eq "nothing remembered" "$(installed_variant)" unknown
remember_build cuda 0.2.0
eq "remembered variant" "$(installed_variant)" cuda
eq "remembered version" "$(build_field version)" 0.2.0
eq "version from the file" "$(app_version)" 0.2.0
printf 'variant=bogus\n' > "$BUILD_FILE"
eq "unknown value"      "$(installed_variant)" unknown
APP_PATH=/usr/bin/dixi
eq "the .deb is cpu"    "$(installed_variant)" cpu
OS=mac; eq "mac is metal" "$(installed_variant)" metal
OS=$real_os

# --- --update never downgrades ---------------------------------------------------------------
version_newer 0.2.1 0.2.0 && r=yes || r=no;  eq "0.2.1 newer than 0.2.0"  $r yes
version_newer 0.10.0 0.9.1 && r=yes || r=no; eq "0.10.0 newer than 0.9.1" $r yes
version_newer 0.2.0 0.2.0 && r=yes || r=no;  eq "same version not newer"  $r no
version_newer 0.1.1 0.2.0 && r=yes || r=no;  eq "older not newer"         $r no

# --- install.sh arguments -----------------------------------------------------------------------
bash "$SKILL_DIR/scripts/install.sh" --gpu rocm >/dev/null 2>&1; eq "--gpu rocm refused" $? 2
bash "$SKILL_DIR/scripts/install.sh" --gpu >/dev/null 2>&1;      eq "--gpu without a value refused" $? 2

echo "== $((n - fails)) of $n passed =="
[ "$fails" -eq 0 ]
