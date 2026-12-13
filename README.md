# Luma

A fast, minimalist, GPU-accelerated image viewer for Windows 10/11, written in Rust.
Its defining feature is **Pure Image Mode**: press `Tab` and every piece of interface —
title bar, borders, toolbars, overlays — disappears, leaving only the photograph.

Formats: JPEG, PNG, WebP (incl. animated), AVIF, GIF (animated), BMP, TIFF, ICO, SVG.
EXIF orientation, ICC → sRGB conversion, transparency (checkerboard) and animation are supported.

## Viewing modes

| Mode | What you see |
|------|--------------|
| **Normal** | Floating toolbar + info bar (auto-hide, fade in on mouse move), prev/next arrows, optional thumbnail browser |
| **Clean** | Image only, native title bar |
| **Pure Image** | Image only. No title bar, no borders, no overlays, no padding (window is fitted to the image aspect ratio) |

The UI never takes layout space — it floats above the image — so zoom and pan are untouched by mode switches.
In Pure Image Mode you can still move the window (drag the image when it fits) and resize it from any edge.

## Default shortcuts (all remappable in Settings → Keyboard)

| Key | Action | Key | Action |
|-----|--------|-----|--------|
| `Tab` | Toggle Pure Image Mode | `Left` / `Right` (`PgUp`/`PgDn`) | Previous / next image |
| `Space` | Toggle interface (Normal ↔ Clean) | `Home` / `End` | First / last image |
| `F11` | Fullscreen | `+` / `-` / wheel | Zoom (cursor-centred) |
| `Esc` | Leave fullscreen, then Pure mode | `0` / `1` | Fit window / 100% |
| `W` / `H` | Fit width / height | `R` / `Shift+R` | Rotate cw / ccw |
| `F` / `Shift+F` | Flip horizontal / vertical | `T` | Thumbnail browser |
| `Ctrl+O` / `Ctrl+Shift+O` | Open image / folder | `Ctrl+,` | Settings |
| `F5` | Reload folder | `Ctrl+Q` / `Ctrl+W` | Quit |

Mouse: wheel = zoom, drag = pan (or move the window when the image fits), double-click = fullscreen
(configurable: zoom), middle-click = toggle fit / 100%. Drag & drop files or folders onto the window.

## Build

Requirements: a recent stable Rust (**1.98+** when the default `avif` feature is on) and, on Windows,
the MSVC build tools (`rustup default stable-x86_64-pc-windows-msvc`).

```powershell
cargo run --release -- "C:\Pictures\photo.jpg"
cargo test
cargo build --release            # target\release\luma.exe
./scripts/package.ps1            # dist\Luma-portable-win64.zip
iscc installer\luma.iss          # dist\Luma-setup.exe (Inno Setup 6)
```

`cargo build --release --no-default-features` builds without AVIF/SVG (smaller, older toolchains).
The GitHub Actions workflow in `.github/workflows/release.yml` builds the exe, portable zip and installer on a Windows runner.

Release profile: fat LTO, one codegen unit, `panic = "abort"`, stripped.

Settings live in `%APPDATA%\Luma\Luma\config\settings.toml`; logs in release builds go to `luma.log` next to it.
Portable use: the settings file location is fixed; delete it to reset.

## Documentation

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the architecture, rendering pipeline, borderless
window implementation, GPU resource management, roadmap and known limitations.

## Notes on folder order and Pure mode

- **Folder order** (Settings → Viewing): "Name" uses the same natural comparison as File Explorer (`StrCmpLogicalW` on Windows). If your Explorer window is sorted by date or size, pick the matching option.
- Entering Pure Image Mode keeps the image at the same on-screen size and position when "Fit to window" is active; leaving it restores the previous window.
- The thumbnail strip scrolls with the mouse wheel and animates selection and hover.
