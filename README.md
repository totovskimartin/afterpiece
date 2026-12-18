# Afterpiece

Windows desktop app for saving the last stretch of gameplay and trimming it afterward. Capture, encoding, hotkeys, and files run in Rust. The window is a Tauri 2 app.

## Install

Get it from the [Afterpiece site](https://totovskimartin.github.io/afterpiece/), or download the latest installer from [Releases](https://github.com/totovskimartin/afterpiece/releases). Run `Afterpiece_*_x64-setup.exe`. An MSI build is attached to the same release.

The installer is per-user and does not need administrator rights. Clips are saved to `Videos\Afterpiece`.

## What it does

- Keeps a rolling replay of the desktop and writes an MP4 when you press a shortcut.
- Records game audio, and the microphone when that setting is on.
- Lists clips in the app. Open one to watch it, trim it, or show it in its folder.
- Two shortcuts, each with its own length. Change them in Settings.

## Develop

Install the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) (Rust, Visual Studio Build Tools, WebView2), then:

```bash
npm install
npm run tauri dev
```

A version tag such as `v0.1.0` runs the Build check first. The installers are published only after that check passes.
