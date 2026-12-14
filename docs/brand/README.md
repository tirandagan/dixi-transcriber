# Dixi

The mark is a boarding pass shaped like a speech bubble. Three openings in the ticket form the waveform. The right stub stays separate, even in the single-colour menu bar icon.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="logo-horizontal.svg">
  <img src="logo-horizontal-light.svg" width="262" alt="dixi">
</picture>

## Files

Each master SVG has a PNG of the same name beside it. The standard mark and horizontal logo go on dark surfaces. Use the `-light` pair on pale surfaces. All four have transparent backgrounds.

| Master | Use |
| --- | --- |
| [mark.svg](mark.svg) · [mark-light.svg](mark-light.svg) | Symbol alone, 500 × 500 |
| [logo-horizontal.svg](logo-horizontal.svg) · [logo-horizontal-light.svg](logo-horizontal-light.svg) | Symbol and lowercase Space Grotesk wordmark, 1048 × 380 |
| [app-icon-1024.svg](app-icon-1024.svg) | Desktop icon. Keep the full 1024 × 1024 navy square. The mark has 102 px of clearance on each side. Leave corner masking to the platform. |
| [cover.svg](cover.svg) | README card, 1200 × 480. [cover.webp](../cover.webp) is the lossless web export. |
| [social-1200x630.svg](social-1200x630.svg) | GitHub social preview with an inset ticket and opaque margins. Upload the [PNG](../social-1200x630.png). |

The [Tauri icons directory](../../app/src-tauri/icons/) holds the generated macOS `icon.icns`, Windows `icon.ico`, desktop and store PNGs, and Android and iOS sizes. The tray artwork in the same directory has its own SVG masters.

| Tray state | Symbol | macOS template, 22 px | Retina, 44 px | Windows and Linux, 32 px |
| --- | --- | --- | --- | --- |
| Idle | Waveform | `tray-idle.png` | `tray-idle@2x.png` | `tray-idle-color.png` |
| Recording | Filled dot in a ring | `tray-recording.png` | `tray-recording@2x.png` | `tray-recording-color.png` |
| Transcribing | Lines of type | `tray-transcribing.png` | `tray-transcribing@2x.png` | `tray-transcribing-color.png` |

Use the black-on-transparent templates at 22 points with system tinting enabled. Keep the colour versions on their navy backing so the cutouts read on either taskbar theme.

## Colour and spacing

| Colour | Role |
| --- | --- |
| Navy `#0A0E1C` | Board, app icon, and ink on pale surfaces |
| Panel `#111830` | Ticket panel and keycap |
| Orange `#FB923C` | Lit ticket, key and held state |
| Teal `#2DD4BF` | Local status and transcribing tray artwork |
| Text `#E2E8F0` | Stub, wordmark and primary copy on navy |
| Muted `#8B96AE` | Grid, perforations and waveform strip |

Allow one stub width (one fifth of the symbol width) around the visible artwork, including the tail. Apply this to the outside of the complete horizontal logo. The platform icons already include their own padding. Preserve the cutouts and the gap between ticket and stub.

Use the standalone symbol at **16 px wide** or larger and the horizontal logo at **80 px wide** or larger. Below 80 px use the symbol alone.

## Changing the name

1. Open both horizontal SVGs. Keep `<g id="mark">` intact. Replace the outlines inside `<g id="wordmark">` and adjust that group's translation to suit the new lettering.
2. Set the new lowercase name in [Space Grotesk](../../app/static/fonts/space-grotesk-latin.woff2) at weight 700, size 390 in SVG units, with −0.045 em tracking. Align the first visible edge at x = 444 and the baseline at y = 310. Convert the type to paths and retain the group's fill.
3. Adjust the SVG width and viewBox to fit the right edge. Update the title and accessible label. In both cards replace the `heading` group using title case, Space Grotesk 700 at 180 with −0.05 em tracking. Update the SVG titles throughout.
4. Export the changed masters and rebuild the WebP. The app and tray symbols contain no lettering.

## Rendering

The SVGs contain original geometry and outlines shaped with HarfBuzz and FontTools from the [bundled fonts](../../app/static/fonts/). The cards use Inter for the instruction and JetBrains Mono for labels, the key and local status. The SVGs render offline without installed fonts.

From the repository root, run these commands to refresh the rasters. The final command regenerates the platform set from the square PNG.

```sh
for source in docs/brand/*.svg docs/brand/cover.svg docs/brand/social-1200x630.svg app/src-tauri/icons/tray-*.svg
do
  rsvg-convert "$source" -o "${source%.svg}.png"
done
cwebp -lossless -exact docs/cover.png -o docs/cover.webp
(cd app && npm run tauri icon ../docs/brand/app-icon-1024.png)
```
