# DevTrace

Native GTK3 Linux diagnostics desktop application + Rust daemon.

- Collects systemd journal (system, user, kernel) and pacman log events
- Groups events into incidents; kernel events appear only in the dedicated Kernel pane
- Clickable overview cards, monitoring on/off toggle, autostart on/off toggle, central Clear all logs button, expandable incident errors, searchable logs, resolution history
- AI investigations via any OpenAI-compatible provider, Anthropic, Gemini, or a custom provider
- Built-in providers use hardcoded official base URLs (custom providers enter one); model is chosen from the fetched model dropdown; settings are verified with a live request before saving
- API tab includes a Clear all saved API settings button that deletes the stored provider, API key, model, and base URL
- Native desktop-only application talking to the daemon over a Unix socket

## Run from source

```bash
./start_devtrace.sh
```

## Build AppImage

```bash
cargo build --release -p devtrace-daemon
cp target/release/devtrace-daemon packaging/appimage/AppDir/usr/bin/devtrace-daemon
LD_LIBRARY_PATH="$PWD/squashfs-root/usr/lib:${LD_LIBRARY_PATH:-}" ARCH=x86_64 \
  ./squashfs-root/usr/bin/appimagetool packaging/appimage/AppDir \
  packaging/appimage/DevTrace-x86_64.AppImage
```

Run with `./packaging/appimage/DevTrace-x86_64.AppImage`.
