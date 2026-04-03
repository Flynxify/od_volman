# Windows Sound Monitor (OpenAction)

Komplettes Source-ZIP mit:
- korrigierter manifest.json
- wiederhergestellten Farbfeldern im Property Inspector
- echter Border-Overlay-Logik statt Vollflächen-Einfärbung
- sauber getrennten `fill_lines` (horizontal) und `vertical_lines` (vertikal)
- optisch korrigierter `middle`-Platzierung für Einzel-Elemente
- `classic bars` mit Abstand

## Build

```powershell
cargo clean
cargo build --release
```

Dann `target\release\windows-sound-monitor.exe` neben `manifest.json` legen.
