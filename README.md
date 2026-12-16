<div align="center">

<img src="assets/luma-256.png" width="120" alt="Luma logo">

# Luma

**A fast, GPU-accelerated image viewer for Windows. Press `Tab` and everything disappears. Only the photograph remains.**

[![Release](https://img.shields.io/github/v/release/Dreamer4/luma?style=for-the-badge&color=e0457b)](https://github.com/Dreamer4/luma/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/Dreamer4/luma/total?style=for-the-badge&color=6c5ce7)](https://github.com/Dreamer4/luma/releases)
[![Platform](https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0078d4?style=for-the-badge&logo=windows11&logoColor=white)](#install)
[![Rust](https://img.shields.io/badge/built%20with-Rust-dea584?style=for-the-badge&logo=rust&logoColor=black)](https://www.rust-lang.org)
[![License](https://img.shields.io/github/license/Dreamer4/luma?style=for-the-badge&color=3fb950)](LICENSE)

<img src="docs/banner.png" alt="Luma banner" width="100%">

</div>

## Screenshots

<table>
<tr>
<td width="50%"><b>Normal mode</b><br><img src="docs/screenshots/normal.png" alt="Normal mode"></td>
<td width="50%"><b>Pure Image Mode</b><br><img src="docs/screenshots/pure.png" alt="Pure Image Mode"></td>
</tr>
<tr>
<td width="50%"><b>Thumbnail browser</b><br><img src="docs/screenshots/thumbnails.png" alt="Thumbnail browser"></td>
<td width="50%"><b>Settings and custom shortcuts</b><br><img src="docs/screenshots/settings.png" alt="Settings"></td>
</tr>
</table>

## Install

**Download** the latest build from the [Releases page](https://github.com/Dreamer4/luma/releases/latest):

- `Luma-setup.exe`: Windows x64 installer with file associations
- `Luma-portable-win64.zip`: portable build, unzip and run `Luma.exe`

Both are built automatically by GitHub Actions whenever a version tag (`v*`) is pushed.

> Windows SmartScreen may show "Unknown publisher" because the installer is not code-signed. Choose **More info → Run anyway**.

Or build it yourself, see [Build](#build).

## Features

### Viewing
- [x] **Pure Image Mode**: no title bar, borders, UI or padding; the window fits the image
- [x] Optional rounded window corners in Pure mode (Settings → Viewing)
- [x] "Pin on top" button keeps the window above all other windows
- [x] Normal, Clean and Pure modes; the image never moves when you switch
- [x] In Pure mode, faint minimise / maximise / close buttons fade in when you move the mouse and turn solid under the pointer
- [x] Pure mode keeps your image the same size when you enter it, and you can still drag, resize from any edge or press `Esc` to close
- [x] The window opens at up to 90% of the screen, shaped to the image's aspect ratio
- [x] "Fit window to image" toolbar button wraps the window around the image exactly as shown (zoom and pan included), stopping at the screen edges
- [x] Cursor-centred zoom, pan, fit window / width / height, 100%, rotate and flip
- [x] Smooth, GPU-rendered scaling (bicubic zoom-in, trilinear + anisotropic zoom-out)
- [x] Transparency checkerboard, EXIF orientation and ICC to sRGB colour conversion

### Formats
- [x] JPEG, PNG, WebP (including animated), GIF (animated), BMP, TIFF, ICO
- [x] AVIF and SVG
- [x] Very large images via a downscaled preview

### Browsing
- [x] `Delete` moves the current image to the Recycle Bin and shows the next one
- [x] Folder order that matches File Explorer; other sort orders in Settings
- [x] Preloading of neighbouring images for instant navigation
- [x] Responsive toolbar: when the window gets narrow, buttons that no longer fit move into a burger menu (scrollable)
- [x] Smooth, animated thumbnail strip with mouse-wheel scrolling and hover / selection effects
- [x] Drag and drop files or folders

### Performance
- [x] wgpu on DX12, Vulkan or OpenGL, with automatic fallback
- [x] The first image is decoded while the window and GPU start up; large images use all CPU cores and the GPU builds the mip chain
- [x] Two-tier cache: decoded images in RAM and textures on the GPU
- [x] Zero CPU use while idle

### Updates
- [x] Settings → About shows the version and links, and checks GitHub Releases for a newer version (at startup, or on demand). An **Update** button appears when one is available; the startup check can be turned off.

### Customisation
- [x] Every shortcut is remappable, including `Esc` behaviour (close or just leave Pure mode)
- [x] Interface scale (applied smoothly), accent and background colours, filtering options
- [x] Settings stored as plain TOML

## Shortcuts

All shortcuts can be changed in **Settings → Keyboard**.

| Key | Action | Key | Action |
|-----|--------|-----|--------|
| `Tab` | Toggle Pure Image Mode | `Left` / `Right` | Previous / next image |
| `Space` | Toggle interface | `Home` / `End` | First / last image |
| `F11` | Fullscreen | `+` / `-` / wheel | Zoom |
| `Esc` | Leave fullscreen, otherwise close Luma (configurable) | `0` / `1` | Fit window / 100% |
| `W` / `H` | Fit width / height | `R` / `Shift+R` | Rotate cw / ccw |
| `F` / `Shift+F` | Flip horizontal / vertical | `T` | Thumbnail browser |
| `Ctrl+O` / `Ctrl+Shift+O` | Open image / folder | `Ctrl+,` | Settings |
| `F5` | Reload folder | `Ctrl+Q` / `Ctrl+W` | Quit |
| `Delete` | Move image to Recycle Bin | `P` | Pin on top |
| `Ctrl+0` | Fit window to image | | |

Mouse: wheel zooms, drag pans (or moves the window when the image fits), double-click toggles fullscreen, middle-click toggles fit / 100%.

## Build

You need a recent stable Rust (**1.98+** with the default `avif` feature), the MSVC build tools and [NASM](https://www.nasm.us) (`winget install NASM.NASM`) for AVIF decoding.

```powershell
cargo run --release -- "C:\Pictures\photo.jpg"
cargo test
cargo build --release            # target\release\luma.exe
./scripts/package.ps1            # dist\Luma-portable-win64.zip
iscc installer\luma.iss          # dist\Luma-setup.exe (Inno Setup 6)
```

`cargo build --release --no-default-features` builds without AVIF and SVG (smaller, no NASM needed).
Settings live in `%APPDATA%\Luma\Luma\config\settings.toml`; delete the file to reset.

## Documentation

[Architecture, rendering pipeline and known limitations](docs/ARCHITECTURE.md)

## License

[MIT](LICENSE)
