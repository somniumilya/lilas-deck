[English](README.md) · [Español](README.es.md) · [Русский](README.ru.md)

# lilas-deck

Ecosistema dual-node en **Rust** (`lilas-proto` + `lilas-daemon` + `lilas-tui`) diseñado para Linux embebido de baja RAM (binarios estáticos `musl` para **ARMv7** y **ARM64** de ~1 MiB, `<1%` CPU en Tegra 3).

## Crates del workspace
- **`crates/lilas-proto`**: Protocolo TCP JSON-Lines (`WireMsg`, `TelemetryFrame`, `BridgeCmd`, `SecTool`), parser **ELM327 OBD-II** completo y paleta **Vrubel — Las Lilas**.
- **`crates/lilas-daemon`**: Demonio asíncrono en Tokio (`:7700`) con streaming en vivo de herramientas de laboratorio de seguridad (timeout 90 s, cancelación y sanitización estricta), puente de portapapeles X11 y grabador OBD-II/moto (`.jsonl` / `.md`).
- **`crates/lilas-tui`**: Cabina `ratatui` con redibujado bajo demanda (`<1%` CPU), 4 pestañas (`Sec Lab`, `Bridge & Media`, `Malla & Nodos`, `OBD-II / Moto`) y modo CLI one-shot (`--send-video`, `--send-audio`, `--send-pdf`, `--send-clip`).

## Variables de entorno
- `LILAS_DAEMON_HOST` — Host/IP del demonio (por defecto `127.0.0.1`)
- `LILAS_LAB_HOST` — Host del laboratorio a sondear (por defecto `127.0.0.1`)
- `LILAS_REPORT_REMOTE` — Destino opcional `host:/ruta/reportes` para sincronizar reportes Markdown por SSH
- `~/.config/lilas/token` — Token compartido (`chmod 600`)

## Compilar y probar

```bash
cargo test --workspace
cargo build --release --workspace
```

## Licencia
MIT — Alex Emmanuel García Nolasco (`somniumilya`).
