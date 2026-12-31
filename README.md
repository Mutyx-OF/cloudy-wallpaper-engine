# Cloudy Wallpaper Engine

A beautiful, lightweight, free and open-source wallpaper engine for **Windows 10/11**, built by **MutyX**.

![License: MIT](https://img.shields.io/badge/license-MIT-8b5cf6)
![Tauri 2](https://img.shields.io/badge/Tauri-2-22d3ee)

> ⚠️ **Early preview (v0.1.2)** — static wallpapers, video wallpapers, library,
> playlists, rotation and resource-aware pausing are working today. Animated
> GIF wallpapers are still *planned*, not faked: the engine reports
> `RenderError::Unavailable` for them until that backend lands.

![Design reference](docs/screenshot-placeholder.png)

## Features

- **Static wallpapers** applied through the native `IDesktopWallpaper` COM API
  — per-monitor assignment, no registry hacks, no admin rights.
- **Video wallpapers (MP4, WEBM)** played by Direct3D 11 + Media Foundation
  (source reader, hardware decoding when available, NV12 through
  `ID3D11VideoProcessor`, flip-model swap chain) in a dedicated window hosted
  behind the desktop icons (`Progman`/`WorkerW`), cropped to fill the screen.
  Play/pause/resume/stop, volume, mute, loop, playback speed (0.25×–4×) and a
  real **FPS cap** (Auto = every source frame, or 15–240 FPS). Recovers
  automatically when Explorer restarts. **HEVC (H.265) videos** are converted
  once to H.264 with the bundled FFmpeg and cached, because Windows has no
  built-in HEVC decoder. (GIF/animated wallpapers: planned.)
- **Discover** — the full live-wallpaper catalog from
  [livewallpapers4free.com](https://livewallpapers4free.com/)
  (all listing pages, cached for 6 hours), with search, category filters and
  sorting. Download opens a popup that lists the available qualities (Full HD,
  2K QHD, 4K UHD, 8K UHD); the chosen MP4 is saved to
  `%USERPROFILE%\Videos\Cloudy Wallpapers\<title> (<quality>).mp4` and added
  to the library. HTTP uses Windows' built-in `curl.exe`; only
  `livewallpapers4free.com/download/<id>/` links are accepted.
- **Resource-aware pausing** — automatically pauses rendered wallpapers while
  a fullscreen app is in the foreground, on battery power, or when the window
  is minimized (each toggle is in Settings → Performance).
- **Library** — import via file picker *or* drag & drop (JPG, JPEG, PNG, WEBP,
  BMP, MP4, WEBM, GIF), automatic thumbnails, favourites, rename, sort/filter,
  missing-file detection.
- **Playlists** — interval rotation with shuffle and repeat modes.
- **Monitor settings** — assign a different wallpaper to every connected
  display; primary-first ordering, friendly monitor names.
- **Settings** — persisted as validated TOML; corrupted files are backed up to
  `.corrupt` and fall back to defaults instead of crashing.
- **System tray** — show/hide, next wallpaper, pause, quit; closing the window
  parks the app in the tray so the engine keeps running.
- **Native feel** — custom title bar, Ctrl+K search, dark UI built from the
  design mockup (Manrope, violet/cyan palette), reduced-motion support.
- **Private** — no telemetry, no accounts. The only network traffic is the
  Discover page talking to livewallpapers4free.com (catalog + downloads you ask for).

## Built with

| Layer     | Tech                                             |
| --------- | ------------------------------------------------ |
| Shell     | [Tauri 2](https://tauri.app) (Rust)              |
| UI        | React 19 · TypeScript (strict) · Vite · Tailwind CSS 4 |
| Motion    | Framer Motion · CSS transitions                   |
| Icons     | Lucide React                                      |
| Platform  | `windows` crate — `IDesktopWallpaper`, `IMFMediaEngine` (Media Foundation), `EnumDisplayMonitors`, `GetSystemPowerStatus`, registry |

## Developing

Prerequisites: **Rust** (stable), **Node.js ≥ 20**, **Windows 10/11**.

```powershell
npm install
npm run tauri dev      # launches the app with hot-reload
```

Other useful scripts:

```powershell
npm run typecheck      # tsc --noEmit
npm run build          # typecheck + production bundle
cargo test --workspace # Rust unit tests
cargo fmt --check      # formatting (CI)
cargo clippy --workspace -- -D warnings
```

## Project structure

```
cloudy-wallpaper-engine/
├── crates/
│   ├── wallpaper-core/       # Engine coordinator + events
│   ├── wallpaper-settings/   # TOML settings, validation, backups
│   ├── wallpaper-library/    # Library store, import, thumbnails
│   ├── wallpaper-playlists/  # Playlist store + rotation logic
│   ├── wallpaper-renderer/   # Renderer trait, host, static backend
│   ├── windows-platform/     # Win32/COM wrappers (wallpaper, monitors, power)
│   └── wallpaper-ui/         # Tauri app: commands, tray, setup
├── src/                      # React frontend (pages, components, store)
└── index.html / vite.config.ts
```

## Roadmap

- [x] Phase 1 — foundation, tray, settings, static wallpapers
- [x] Phase 2 — library, thumbnails, events, monitors, tests
- [~] Phase 3 — video playback done (Media Foundation, desktop host, Explorer
      recovery); GIF playback still planned
- [~] Phase 4 — playlist rotation scheduler done; per-monitor playlists planned
- [~] Phase 5 — auto-pause, Discover (wallsflow.com catalog + downloads) done;
      light theme, video thumbnails and UI polish planned
- [ ] Phase 6 — installer, screenshots, CI

See [`TODO.md`](TODO.md) for the detailed list.

## License

[MIT](LICENSE) © MutyX

Bundled converter: [FFmpeg](https://ffmpeg.org) (GPLv3, gyan.dev essentials
build). Its license text ships with the app as
`binaries/FFMPEG-LICENSE.txt`. The binary is not in git because it is larger
than GitHub's file limit; `npm run build` (or `node scripts/fetch-ffmpeg.mjs`)
downloads and verifies it into `crates/wallpaper-ui/binaries/ffmpeg.exe` when
it is missing.
