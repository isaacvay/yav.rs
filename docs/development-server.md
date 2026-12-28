# Development Server & Live Reload

The Yav development server (`yav dev`) provides a lightning-fast feedback loop with file watching, incremental Tailwind compilation, and state-preserving live reloading.

## Quick Start

Start the development server from the root of any Yav project:

```bash
yav dev
```

Options:
- `-p, --port <PORT>`: Specify local application port (defaults to `3000` or `[server].port` in `package.yavml`).
- `--check-only`: Validate manifest, Tailwind CSS, and run `cargo check --workspace --all-targets` without binding a port.

## Architecture & How It Works

```
[File Change Detected] (notify watcher)
          │
          ├── .css file ──> Standalone Tailwind CLI ──> SSE CssReload (instant CSS swap)
          │
          ├── public/ asset ──────────────────────────> SSE Reload (page refresh)
          │
          └── .rs / .yavml / Cargo.toml ──────────────> Cargo Recompile
                                                               │
                                         ┌─────────────────────┴────────────────────┐
                                         ▼                                          ▼
                                   [Build Success]                           [Build Failure]
                                         │                                          │
                             Kill & restart child app                    Broadcast Error event
                                         │                                          │
                               SSE Reload (DOM Morph)                     Display dark-mode overlay
```

### 1. Multi-Stage Change Classification

The development server automatically classifies changes:
- **CSS-only changes**: Triggers the standalone Tailwind CLI and dispatches a lightweight `CssReload` event to swap stylesheet links in the DOM without losing JavaScript state or scroll position.
- **Static assets**: Reloads the browser when files in `public/` are added or changed.
- **Rust code changes**: Automatically identifies the modified crate (`detect_crate_from_path()`) and runs a targeted incremental `cargo check -p <crate>` before restarting the server binary cleanly across all platforms (Windows process tree termination via `taskkill`, Unix/Linux/macOS process group termination via POSIX signals), then triggers DOM morphing.

### 2. State-Preserving DOM Morphing

When a page reload event fires, the client script fetches the newly rendered HTML from the server and performs a structural **DOM morphing** pass (`morphElement`) with smooth opacity transitions:
- Text, element attributes, and dynamic `<meta>` tags in `<head>` are diffed and updated in-place.
- Form inputs and textareas that are currently focused or filled retain their user values, as well as cursor and text selection ranges (`selectionStart` / `selectionEnd`).
- Checkboxes and radio buttons retain their checked state.

### 3. Dark-Mode Compiler Error Overlay

If your Rust code fails to compile, Yav **never masquerades an error as a success** and never drops you on a broken white screen.
Instead:
- The exact rustc error (file name, line number, and compiler diagnostic) is captured.
- An interactive, accessible dark-mode error modal (`#yav-error-overlay`) constructed via `createElement` + `textContent` (no `innerHTML`, Trusted-Types-safe) is pushed to all connected browsers.
- Once you fix the code in your editor and save, the error overlay vanishes automatically and the page updates.

### 4. Passive Update Notification
`yav dev` runs a non-blocking background check against crates.io at most once every 24 hours (cached in `~/.yav/update-check.json`). If a newer `yav-cli` version is available, it prints a single notice suggesting `yav update` without performing any automatic installation.
