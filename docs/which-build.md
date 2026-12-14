# Which build do I download?

Claude picks for you, and so does `scripts/install.sh` on Linux. By hand, from the
[releases page](https://github.com/tirandagan/dixi-transcriber/releases):

| Your machine | Download |
|---|---|
| Mac with Apple silicon | `Dixi_<version>_aarch64.dmg` (always uses the GPU, through Metal) |
| Windows, NVIDIA card with 6 GB or more | `Dixi_<version>_x64-cuda-setup.exe` |
| Windows, another GPU (AMD, Intel, a smaller NVIDIA card) | `Dixi_<version>_x64-vulkan-setup.exe` |
| Windows, no GPU | `Dixi_<version>_x64-setup.exe` |
| Linux, NVIDIA card with 6 GB or more | `Dixi_<version>_amd64-cuda.AppImage` |
| Linux, another GPU | `Dixi_<version>_amd64-vulkan.AppImage` |
| Linux, no GPU | `Dixi_<version>_amd64.AppImage`, or the `.deb` |

Not sure what you have? On Windows, open PowerShell and run `nvidia-smi` (it lists an NVIDIA card
and its memory) and `Get-CimInstance Win32_VideoController | Select-Object Name` (it lists every
display adapter; "Microsoft Basic Display Adapter" means no GPU driver). On Linux, `nvidia-smi` and
`vulkaninfo --summary`. A GPU build that cannot use the GPU still works: it runs on the CPU and
says why in About. On Linux, `scripts/install.sh --gpu cuda|vulkan|cpu` picks a build by hand and
`--update` keeps it.
