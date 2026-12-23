[English](README.md) · [Español](README.es.md) · [Русский](README.ru.md)

# lilas-deck

Двухузловая экосистема кибердеки на **Rust** (`lilas-proto` + `lilas-daemon` + `lilas-tui`) для встраиваемого Linux с малым объёмом ОЗУ (статические бинарники `musl` для **ARMv7** / **ARM64** ~1 МиБ, `<1%` CPU на Tegra 3).

## Состав workspace
- **`crates/lilas-proto`**: Протокол TCP JSON-Lines (`WireMsg`, `TelemetryFrame`, `BridgeCmd`, `SecTool`), парсер **ELM327 OBD-II** и цветовая палитра **Врубель — Сирень**.
- **`crates/lilas-daemon`**: Асинхронный демон на Tokio (`:7700`) с потоковым выводом инструментов лаборатории безопасности (таймаут 90 с, отмена, строгая валидация аргументов), синхронизацией буфера X11 и записью телеметрии OBD-II (`.jsonl` / `.md`).
- **`crates/lilas-tui`**: Интерфейс `ratatui` с перерисовкой по требованию, 4 вкладками (`Sec Lab`, `Bridge & Media`, `Mesh & Nodes`, `OBD-II / Moto`) и CLI-режимом (`--send-video`, `--send-audio`, `--send-pdf`, `--send-clip`).

## Переменные окружения
- `LILAS_DAEMON_HOST` — Адрес демона (по умолчанию `127.0.0.1`)
- `LILAS_LAB_HOST` — Адрес лаборатории (по умолчанию `127.0.0.1`)
- `LILAS_REPORT_REMOTE` — Необязательный путь `host:/path/to/reports` для синхронизации отчётов по SSH
- `~/.config/lilas/token` — Общий токен аутентификации (`chmod 600`)

## Сборка и тесты

```bash
cargo test --workspace
cargo build --release --workspace
```

## Лицензия
MIT — Alex Emmanuel García Nolasco (`somniumilya`).
