# Game Capture

Native **Windows desktop** app (`.exe` via NSIS/MSI), not a website. Tauri 2 hosts a WebView2 UI; capture, encode, hotkeys, and file I/O run in Rust (`windows_subsystem = "windows"`). Linux/`npm run dev` is a preview/mock so this repo can be built off Windows.

## This folder

This is a standalone git repo on `main` with **no GitHub remote yet**. Open this directory on your PC, then when you are ready:

```bash
git remote add origin https://github.com/totovskimartin/game-capture.git
git push -u origin main
```

Create the empty GitHub repo first (or pick another name). Do not use `npm run dev` as the product — that is a browser mock.

Detect the game you are playing, keep a rolling encoded buffer, and dump the last 15 / 30 / 60 seconds with a global hotkey.

## What it does

- **Game detection** — foreground window title + process path. Steam (`steamapps\common\…`, Steam parent process), Epic/Xbox/Riot path heuristics, Unity/Unreal window classes, and a known-exe table (CS2, VALORANT, Elden Ring, …). Sticky lock stays on that process until it exits.
- **Rolling replay buffer** — frames are resized to the configured resolution, JPEG-encoded at the configured quality/FPS, and kept for 60 seconds in memory.
- **Hotkeys** — `F8` / `F9` / `F10` save the last 15 / 30 / 60 seconds (also buttons in the Capture tab). Registered with `tauri-plugin-global-shortcut` so they work while a game is focused.
- **Recordings** — left-nav library, newest first, grouped by day. Each clip has a 480×270 still thumbnail (companion `.jpg` next to the AVI) and the official game icon overlaid. Click a clip to play it **in the app** (MJPEG frames + mic PCM). Explorer is only for the save folder.
- **Official game icons** — Steam library capsules / publisher art for every title in the known-game table (CS2, VALORANT, Fortnite, Elden Ring, …). Unknown processes fall back to the Windows exe icon, then an identicon.
- **Settings** — resolution, FPS (30/60), quality (low/medium/high), save folder, microphone on/off. Stored in the OS config dir (`%AppData%\game-capture\settings.json` on Windows).

Clips are Motion-JPEG AVI plus a JSON sidecar. VLC and Windows players open them. Default folder: `Videos/Game Capture`.

## Capture path

```
FrameSource (DXGI on Windows, synthetic elsewhere)
  → scale + JPEG encode
  → ReplayBuffer (60s)
  → F8/F9/F10 → MJPEG AVI (+ PCM if mic is on)
```

On Windows the live backend is **DXGI Desktop Duplication** (`IDXGIOutputDuplication` via D3D11). The output that contains the game window is duplicated, the frame is cropped with `DwmGetWindowAttribute(DWMWA_EXTENDED_FRAME_BOUNDS)`, then CPU-read from a staging texture.

**Windows Graphics Capture** (`Windows.Graphics.Capture`: `GraphicsCaptureItem`, `Direct3D11CaptureFramePool`, `IDirect3DDevice` via `CreateDirect3D11DeviceFromDXGIDevice`) is the right API for exclusive-fullscreen titles. This slice detects whether WGC is present (`GraphicsCaptureSession::IsSupported`) and keeps a `FrameSource` trait so that backend can replace DXGI without touching the buffer or muxer. DXGI is used first because it is a complete GPU readback path in this repo.

Microphone uses **cpal** (WASAPI on Windows) into a 60s PCM ring, interleaved into the AVI when enabled. System/game loopback is not mixed yet — that is WASAPI loopback on the render device (`AUDCLNT_STREAMFLAGS_LOOPBACK`).

## Windows-only limitations

| Capability | This slice |
| --- | --- |
| DXGI Desktop Duplication | Implemented (`src-tauri/src/capture/dxgi.rs`), Windows only |
| Windows Graphics Capture | Availability check only; exclusive fullscreen may be black on DXGI |
| Global hotkeys while a game is focused | Windows (and other desktops via the plugin); game anti-cheat may still swallow keys |
| Official game icons | Bundled Steam/publisher store art for known titles |
| Exe game icons | `SHGetFileInfoW` on Windows for unknown titles; identicons last |
| Clip thumbnails | Mid-buffer JPEG still written beside each AVI |
| Game/system audio loopback | Not captured (WASAPI loopback documented above) |
| Protected / exclusive fullscreen / HDR | May fail or look wrong until WGC + color conversion land |
| Overlay / anti-cheat | Some titles block capture APIs |

Non-Windows builds compile and run the **real buffer + encode + AVI path** with a synthetic frame source so CI and Linux hosts can test save/settings/library without a GPU capture API.

## Run on your Windows PC

Install the [Tauri 2 prerequisites](https://v2.tauri.app/start/prerequisites/) (WebView2, VS Build Tools, Rust 1.92+). Then in this folder:

```bash
npm install
npm run tauri dev
```

That opens a native **Game Capture** window. GPU capture (DXGI) only works on Windows.

Frontend only (browser mock, no GPU capture):

```bash
npm run dev
```

Rust unit tests for the buffer, JPEG encoder, and AVI muxer:

```bash
cd src-tauri && cargo test
```

## Hotkeys

| Key | Action |
| --- | --- |
| F8 | Save last 15 seconds |
| F9 | Save last 30 seconds |
| F10 | Save last 60 seconds |

If the buffer is shorter than requested, the clip is whatever is buffered.
