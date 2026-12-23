[English](README.md) · [Español](README.es.md) · [Русский](README.ru.md)

# lilas-deck

Dual-node **Rust** cyberdeck ecosystem (`lilas-proto` + `lilas-daemon` + `lilas-tui`) built for low-RAM embedded Linux (**ARMv7** / **ARM64** static `musl` binaries ~1 MiB, `<1%` CPU on Tegra 3).

## Workspace Crates
- **`crates/lilas-proto`**: TCP JSON-Lines wire protocol (`WireMsg`, `TelemetryFrame`, `BridgeCmd`, `SecTool`), full **ELM327 OBD-II** parser, and **Vrubel — The Lilacs** color palette.
- **`crates/lilas-daemon`**: Async Tokio daemon (`:7700`) streaming live output from whitelisted security lab tools (90 s timeout, cancellation, strict argument sanitization), X11 clipboard bridge, and OBD-II/motorcycle telemetry recorder (`.jsonl` / `.md`).
- **`crates/lilas-tui`**: On-demand `ratatui` cockpit (0 idle redraws) with 4 tabs (`Sec Lab`, `Bridge & Media`, `Mesh & Nodes`, `OBD-II / Moto`) and one-shot CLI flags (`--send-video`, `--send-audio`, `--send-pdf`, `--send-clip`).

## Configuration (Environment Variables)
- `LILAS_DAEMON_HOST` — Daemon IP/hostname fallback (default: `127.0.0.1`)
- `LILAS_LAB_HOST` — Security lab host to probe (default: `127.0.0.1`)
- `LILAS_REPORT_REMOTE` — Optional `host:/remote/dir` for syncing Markdown reports over SSH
- `~/.config/lilas/token` — Shared authentication token (`chmod 600`)

## Build & Test

```bash
cargo test --workspace
cargo build --release --workspace
```

## License
MIT — Alex Emmanuel García Nolasco (`somniumilya`).
