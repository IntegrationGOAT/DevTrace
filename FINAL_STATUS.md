# DevTrace Status

## Native GTK desktop app

- `packaging/appimage/AppDir/usr/share/devtrace/devtrace-desktop.py`
- Source copy: `crates/devtrace-desktop/src/main.py`
- Rust launcher binary: `crates/devtrace-desktop`

## Daemon

- Build: `cargo build --release -p devtrace-daemon`
- Binary: `target/release/devtrace-daemon`

## UI features

- Overview stat cards are clickable and open the matching incident severity filter, Kernel pane, or Log Explorer
- Overview has a monitoring toggle (pause/resume collection), an autostart on/off toggle (controls XDG login autostart entry and systemd user service enablement), and a central Clear all logs button that wipes stored logs and derived incidents/history while keeping API settings
- Incidents: click to expand complete error details; search via daemon; Clear resets search, filters, results, and errors; no Timeline button
- Kernel Errors pane: only kernel messages; kernel cards expand on click to show complete details; “Investigate with AI →” redirects to the AI Investigation tab without auto-starting
- Log Explorer: working Search and Clear controls
- API: required provider/API key; hardcoded official base URLs for built-in providers and required base URL for custom providers; typable/searchable model field with Fetch models, closest-match completion, and auto-selection at request time when left blank; the custom provider ID field only appears when Custom is selected; live verification on save (compatible with reasoning models that return separate reasoning text); Clear all saved API settings button removes provider, key, model, and base URL
- AI Investigation: compact search-only problem finder (no dropdown, no always-on recent list; matches appear while searching); prompt area for user instructions styled like other input fields with larger, readable text; investigations start only on explicit action and pass the prompt to the provider; One-line Fix is paste-ready bash commands with Copy
- Resolution History: searchable diagnoses with copyable commands

## Build AppImage

```bash
cargo build --release -p devtrace-daemon
cp target/release/devtrace-daemon packaging/appimage/AppDir/usr/bin/devtrace-daemon
LD_LIBRARY_PATH="$PWD/squashfs-root/usr/lib:${LD_LIBRARY_PATH:-}" ARCH=x86_64 \
  ./squashfs-root/usr/bin/appimagetool packaging/appimage/AppDir \
  packaging/appimage/DevTrace-x86_64.AppImage
```

Native desktop only: no browser, no localhost server, and no API credential prompts in startup scripts.
