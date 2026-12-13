# Luma architecture

## Stack

| Concern | Choice |
|---------|--------|
| Window / events | `winit 0.30` |
| GPU | `wgpu 30` (DirectX 12 first, then Vulkan, then OpenGL) via `egui-wgpu`'s surface painter |
| UI | `egui 0.38` (immediate mode; all icons are vector shapes drawn in code) |
| Decoding | `image` (JPEG/PNG/GIF/WebP/BMP/TIFF/ICO), `avif-decode` (pure-Rust rav1d), `resvg` (SVG) |
| Metadata / colour | `kamadak-exif`, `moxcms` (ICC → sRGB) |
| Config / logs | `serde` + `toml`, `tracing` |
| Windows glue | three `dwmapi` calls declared by hand (no `windows` crate) |

## Modules

```
main.rs            logging, event loop
app/               App (winit ApplicationHandler), modes, commands, frame loop
app/viewer.rs      current folder/image, load pipeline, GPU residency, animation
window/            decorations, fullscreen, edge-resize hit testing, fit-window-to-image
renderer/          ImageRenderer (wgpu pipeline, textures, streamed uploads), image.wgsl
image/             Decoded/ImageMeta model, view.rs = zoom/pan/orientation math (unit tested)
decoder/           worker-side decoding, mips, ICC, EXIF, thumbnails
navigation/        folder scan, natural sort, wrap-around
cache/             byte-budgeted LRU of decoded images
thumbnails/        background thumbnail jobs + egui texture LRU
input/             actions, customizable key bindings, event interception
settings/          TOML persistence
ui/                floating bars, canvas interaction, settings window, theme, icons
platform/          Windows-only DWM integration (no-ops elsewhere)
utils/             natural sort, prioritized worker pool
```

## Rendering pipeline

1. A worker thread decodes the file, applies EXIF orientation and the ICC profile, downsizes
   if the image exceeds the GPU limits, **premultiplies alpha** and builds a **CPU mip chain**.
2. The result (`Arc<Decoded>`) goes into the RAM cache and, if it is the current image or a near neighbour,
   the GPU cache. The main thread creates the `wgpu::Texture` and then **streams** pixel rows into it,
   at most 24 MB per frame, so a huge upload never stalls the UI. The previous image stays on screen
   until the new one is fully resident, so navigation never shows a half-loaded image.
3. Every frame the CPU maps the four source-image corners to screen pixels (zoom, pan, rotation, flips) and
   writes them to a 96-byte uniform. The vertex shader emits one triangle-strip quad.
4. The fragment shader chooses the filter: trilinear + 8x anisotropic from the mip chain when minifying;
   Catmull-Rom bicubic (4 bilinear taps) or bilinear when magnifying; exact texel fetch above 12x so pixels
   are crisp. Transparent pixels are composited over an optional checkerboard.
5. The image is drawn through an egui paint callback in **the same render pass as the UI** (UI on top),
   so there is one surface and one present per frame.

Idle cost: the event loop is `ControlFlow::Wait`; redraws happen only on input, animation, uploads or fades.
Measured idle CPU with an image shown: 0 ticks over 10 s.

## Pure Image Mode / borderless window

* `window.set_decorations(false)` removes the title bar and frame (genuine `WS_POPUP`-style window).
* `DwmSetWindowAttribute`: `DWMWA_BORDER_COLOR = NONE` removes the 1 px accent line Windows 11 draws
  around borderless windows, and `DWMWA_WINDOW_CORNER_PREFERENCE = DONOTROUND` square-cuts the corners.
  Both are restored when leaving the mode.
* Windows can restore decorations on maximize/restore/focus; `guard_decorations` re-asserts the mode on
  `Resized` and `Focused`.
* A borderless window has no resize frame, so the app hit-tests a 6 px border on every cursor move,
  shows the matching resize cursor and calls `drag_resize_window`. Dragging the image moves the window
  (`drag_window`) when the image fits, and pans otherwise.
* "Fit window to image" resizes the window to the image's aspect ratio (≤ 90 % of the monitor) so
  there is no letterbox padding; the previous size/position is restored on exit.
* The UI is not just hidden in Pure mode — `ui::draw` does not create any bar/overlay widgets at all.
* Esc peels layers: fullscreen first, then Pure mode. Cursor auto-hides after a configurable delay.

## GPU resource management

* Two cache tiers, both byte-budgeted and LRU: decoded images in RAM (default 512 MB) and textures on the GPU
  (default 512 MB). The current image and its nearest neighbours are pinned.
* Per-image limits derive from the adapter: the device is created with the adapter's maximum texture size
  (capped at 16384) and a single image may use at most ~1/2.7 of the VRAM budget. Larger images are decoded and
  **downscaled to a preview** that fits (marked "reduced preview" in the info bar).
* Preloading is memory-aware: it stops when the RAM cache is 85 % full, and only ±2 neighbours go to the GPU.
* Stale cache entries (file changed on disk) are detected by size + mtime.
* Animated images keep every frame in RAM (bounded) but only one texture on the GPU; frames are written
  with `queue.write_texture`.
* Textures are destroyed explicitly on eviction.

## Roadmap status

| # | Milestone | Status |
|---|-----------|--------|
| 1–2 | Window + image loading | done |
| 3–4 | GPU rendering, smooth zoom/pan | done |
| 5 | Fast navigation (preload, cancel, caches) | done |
| 6 | Pure Image Mode | done (Windows behaviour needs on-device verification, see below) |
| 7–9 | UI, thumbnails, settings, key remapping | done |
| 10 | Performance (streamed uploads, idle CPU) | done; profile on real hardware |
| 11 | Packaging | scripts + CI provided; exe must be built on Windows |

## Known limitations / honest notes

* **Verification**: development and automated testing ran on Linux (unit tests + a software-GL run under Xvfb that
  exercised rendering, navigation, modes, zoom, thumbnails, settings). The Windows-only code (DWM border/corner calls,
  edge resizing, native title bar, Segoe UI loading) compiles only on Windows and has **not** been run there.
* Images larger than the GPU/VRAM budget are shown as a downscaled preview; true tiled streaming of
  gigapixel images is not implemented.
* SVGs are rasterized once (about 2048–4096 px long edge); they are not re-rendered at higher zoom.
* AVIF `irot`/`imir` transforms are not applied. ICC conversion handles RGB profiles (8-bit path).
* Colour management assumes an sRGB display; HDR/wide-gamut output is not handled.
* Filtering is done in gamma space (like browsers), not linear light.
* Memory spike while decoding huge images (a full RGBA copy exists before the preview is made).
