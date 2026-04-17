# Windows Sound Monitor (Stream Deck plugin)

Windows Sound Monitor is an Elgato Stream Deck plugin written in Rust that displays and controls Windows audio endpoints in real time.

It connects to the Stream Deck WebSocket host, monitors Windows playback/capture devices via the Windows Core Audio APIs, and updates key/encoder visuals with live volume + mute state.

## What it does

This plugin adds two Stream Deck actions:

1. **Endpoint Volume (Keypad action)**
   - Shows the selected device's current volume, mute state, and default-device status.
   - Supports customizable visual styles and text overlays.
   - Key press can either toggle mute or set the selected output device as default.

2. **Encoder Volume (Encoder action)**
   - Shows compact volume status for Stream Deck+ encoder slots.
   - Encoder rotation changes volume in configurable steps.
   - Encoder press can toggle mute or set default output device.

## Currently available features

- **Supports both playback and capture flows** (speakers/headphones and microphones/inputs).
- **Follow default device mode** for dynamic endpoint tracking.
- **Manual device targeting** with explicit endpoint selection.
- **Live audio state monitoring** (volume/mute updates pushed in near real time).
- **Device topology/default-change handling** (refreshes when devices appear/disappear or defaults change).
- **Per-action click behavior**:
  - Toggle mute/unmute
  - Set selected playback device as system default output
- **Rich key rendering options**:
  - Bar visualization styles: classic bars, horizontal fill lines, vertical fill lines
  - Toggleable text layers: device label, percent, status, action hint
  - Adjustable font sizes + top/middle/bottom positioning
  - Custom colors (background, normal/muted visual colors, default-border color)
  - Optional default-device border highlight
- **Unavailable-device fallback UI** showing `N/A` state and reason text.
- **Property Inspector integration** for configuration and live state feedback.

## How to compile

> **Platform note:** The plugin targets **Windows 10+** and uses Win32/Core Audio APIs.

### Prerequisites

- Windows 10 or newer
- Rust toolchain (stable) installed via [`rustup`](https://rustup.rs)
- Cargo (included with Rust)
- Stream Deck software 6.6+

### Build steps

1. Clone the repository:

   ```bash
   git clone <your-repo-url>
   cd od_volman
   ```

2. Build in release mode:

   ```bash
   cargo build --release
   ```

3. The plugin executable will be generated at:

   ```text
   target/release/windows-sound-monitor.exe
   ```

### Packaging for Stream Deck

At minimum, your plugin package should include:

- `manifest.json`
- `target/release/windows-sound-monitor.exe` (renamed/placed to match `CodePath` in `manifest.json`)
- `assets/` (icons)
- `propertyinspector/` (configuration UIs)

In the provided `manifest.json`, `CodePath`/`CodePathWin` are set to:

- `windows-sound-monitor.exe`

So make sure that exact executable name is present at the package root when bundling your `.sdPlugin`.

## Project structure (quick map)

- `src/main.rs` — app event loop, instance lifecycle, rendering updates
- `src/audio.rs` — Windows Core Audio integration + endpoint monitoring
- `src/render.rs` — SVG/data-URL image generation for key/encoder states
- `src/model.rs` — settings/data model shared across plugin + property inspector
- `src/opendeck.rs` — Stream Deck WebSocket host communication layer
- `propertyinspector/` — configuration UIs for keypad and encoder actions

## Notes

- The “Set default output” behavior uses Windows policy interfaces and is intended for playback endpoints.
- For capture endpoints, the UI warns and behavior falls back to mute toggling.
