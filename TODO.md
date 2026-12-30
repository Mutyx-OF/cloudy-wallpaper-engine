# TODO — Cloudy Wallpaper Engine

Status legend: `[x]` done · `[~]` in progress · `[ ]` planned

## Phase 1 — Foundation (MVP) `[x]`
- [x] Tauri 2 + React + TS (strict) + Vite + Tailwind 4 scaffold
- [x] Dark shell: sidebar + custom titlebar + main area (mockup-faithful)
- [x] Tray icon with Show/Next/Pause/Exit
- [x] Settings persistence (TOML, validated, corrupt → `.corrupt` backup)
- [x] Logging (`tracing` + file/appender)
- [x] Static wallpaper application through `IDesktopWallpaper`

## Phase 2 — Library & Core `[x]`
- [x] Wallpaper library import (file picker + drag & drop), JSON persistence
- [x] Thumbnail generation + data-URL previews for the UI
- [x] Library query/sort/favourite/rename/delete + missing-file prune
- [x] Engine coordinator + event bridge (`engine-event`, `library-changed`, …)
- [x] Per-monitor list via `EnumDisplayMonitors` + friendly names
- [x] Unit tests across all crates (workspace tests green)

## Phase 3 — Playback `[~]`
- [x] Video wallpaper rendering via Direct3D 11 + Media Foundation source
      reader (`IMFSourceReader` with D3D manager) → `ID3D11VideoProcessor`
      (NV12→RGB, fill/crop) → DXGI flip-model swap chain; audio by a separate
      audio-only `IMFMediaEngine` that is only created when the file has an
      audio stream
- [x] Desktop host window parented behind icons (`Progman`/`WorkerW`),
      no focus steal, no taskbar button, per-monitor bounds
- [x] Explorer-restart recovery: video worker detects a dead host window,
      re-creates it and re-opens the video, keeping play/pause state
- [x] Audio volume / mute plumbing (host → renderer → engine)
- [x] Loop toggle and video playback speed: `set_playback_rate` command
      (0.25×–4×), live-updated
- [x] Real video FPS cap: `set_video_fps` command / `video_fps` setting
      (0 = every source frame, else 15–240). Presentation is paced in the
      D3D11 engine: capped mode drops late frames, Auto presents each due
      frame on time
- [x] Custom title bar Minimise / Maximise / Close + drag region work
      (Tauri window permissions added in `capabilities/default.json`)
- [x] Auto-pause loop (`policy.rs`): fullscreen app in foreground
      (foreground-window rect covers its monitor), battery power
      (`GetSystemPowerStatus`), minimized/hidden Cloudy window
- [ ] GIF/animated rendering — still returns `RenderError::Unavailable`
      (explicit, never faked)
- [ ] Video thumbnails (library currently generates static thumbnails only)
- [x] Video fill/cover crop (source-rect crop in `ID3D11VideoProcessor`)
- [ ] Hardware-acceleration probe: engine asks Media Foundation for D3D11
      decoding, but the UI does not report whether a GPU decoder was selected

## Phase 4 — Multi-monitor & Playlists `[~]`
- [x] Per-monitor wallpaper assignment (UI + `IDesktopWallpaper`)
- [x] Playlist CRUD, reorder, shuffle, repeat (library + commands + UI)
- [x] Playlist rotation scheduler (`rotation.rs` tick loop, start/stop/skip,
      `rotation-changed` event, tray "Next wallpaper")
- [ ] Per-monitor playlist assignment

## Phase 5 — Optimization `[~]`
- [x] Home dashboard: hero, stats, recently added, quick actions
- [x] Discover: full livewallpapers4free.com live-wallpaper catalog (all
      listing pages, 6 h disk cache), search, category filters, sort; download
      popup lists the available qualities (Full HD, 2K QHD, 4K UHD, 8K UHD) and
      streams the chosen MP4 to
      `%USERPROFILE%\Videos\Cloudy Wallpapers\<title> (<quality>).mp4`
      (`.part` then rename), then imports it into the library
- [x] Settings page (general/performance/wallpaper/storage)
- [x] Toasts, empty states, skeletons, tooltips, reduced-motion
- [ ] Framer Motion entrance animations beyond CSS page transitions
- [ ] Light theme (toggle present, marked "planned")

## Phase 6 — Release `[~]`
- [x] README with feature list, dev instructions, roadmap
- [x] MIT LICENSE (present from scaffold)
- [ ] `cargo tauri build` MSI/NSIS installer
- [ ] Screenshots committed to `docs/`
- [ ] CI (fmt + clippy + test)
- [ ] Startup registry integration smoke-test (manual, no admin)

## Known gaps / notes
- `windows-platform::get_position` is currently only used by tests —
  wire it into the settings "position" preview or remove.
- Frontend `exactOptionalPropertyTypes` off; revisit when TS config tightens.
- Mockup `Main.dc.html` is untouched and remains the visual source of truth.
- `tauri dev` smoke-tested 2026-12-30: app boots, tray installs, import and
  remove round-trip verified against the real data dir.
- Video playback probe (2026-12-30): `RendererHost` applied the sample MP4
  (`1000073851-wallsflow-com.mp4`) to `\\.\DISPLAY1`; status went
  Playing → Paused → Playing → Stopped, and `VideoEngine` played 5 s with no
  Media Foundation error and accepts playback rate changes. Visual check of
  the frames on screen was not done from the build environment.
- Discover networking: wallsflow.com sits behind Cloudflare bot protection
      that returns HTTP 403 to reqwest (native-tls and rustls) and .NET, but
      accepts curl. `discover.rs` therefore runs Windows' built-in
      `C:\Windows\System32\curl.exe` (present since Windows 10 1803) with
      fixed arguments and `--proto =https`. Listing pages are fetched 4 at a
      time with retries because the site answers HTTP 429 in bursts.
- Discover live check (2026-12-30): `cargo test -p wallpaper-ui discover --
      --include-ignored` fetched 1827 wallpapers over 153 pages with 0 failed
      pages. The Discover page and download button were not clicked through
      visually from the build environment.
- `windows-platform` now depends on `windows-core = "0.61"` directly because
  the `#[implement]` macro expansion (COM notify callback) needs it in scope.
- `policy.rs` tests cover memory defaults and the disabled-settings mapping;
  the fullscreen/battery/minimized paths were compiled and reasoned about but
  not exercised on a live desktop transition.
