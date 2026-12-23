mod app;
mod bridge;
mod local_health;
mod net;
mod ui;

use app::App;
use clap::Parser;
use crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, MouseButton, MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use lilas_proto::{BridgeCmd, ControlCmd, WireMsg};
use local_health::LocalHealth;
use net::NetEvent;
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use std::fs;
use std::io::{self, Read};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::mpsc;

#[derive(Parser, Debug)]
#[command(name = "lilas-tui", version, about = "Cockpit nativo en Rust (ratatui) para alice y lena")]
struct Args {
    /// Host del daemon: 'auto' (LAN primero, luego Tailscale) o IP directa
    #[arg(long, default_value = "auto")]
    host: String,

    /// Puerto TCP de lilas-daemon
    #[arg(long, default_value_t = 7700)]
    port: u16,

    /// Ruta al token compartido
    #[arg(long)]
    token_file: Option<PathBuf>,

    /// Modo smoke-test no interactivo: valida N tramas de telemetria y sale con codigo 0
    #[arg(long)]
    smoke_frames: Option<usize>,

    /// Envia comando PlayVideo al puente de lilas-daemon y sale (0 si TUI activa lo recibio, 2 si no)
    #[arg(long)]
    send_video: Option<String>,

    /// Envia comando PlayAudio al puente de lilas-daemon y sale
    #[arg(long)]
    send_audio: Option<String>,

    /// Envia comando OpenPdf al puente de lilas-daemon y sale
    #[arg(long)]
    send_pdf: Option<String>,

    /// Envia texto (o '-' para leer stdin) al portapapeles via lilas-daemon y sale
    #[arg(long)]
    send_clip: Option<String>,
}

fn load_token(custom: Option<PathBuf>) -> String {
    let path = custom.unwrap_or_else(|| {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
        PathBuf::from(home).join(".config/lilas/token")
    });
    fs::read_to_string(&path)
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "lilas-dev-token".to_string())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();
    let token = load_token(args.token_file);

    if let Some(url) = args.send_video {
        return run_send_bridge(&args.host, args.port, &token, BridgeCmd::PlayVideo { url }).await;
    }
    if let Some(url) = args.send_audio {
        return run_send_bridge(&args.host, args.port, &token, BridgeCmd::PlayAudio { url }).await;
    }
    if let Some(path) = args.send_pdf {
        return run_send_bridge(&args.host, args.port, &token, BridgeCmd::OpenPdf { path }).await;
    }
    if let Some(raw_clip) = args.send_clip {
        let text = if raw_clip == "-" {
            let mut buf = String::new();
            io::stdin().read_to_string(&mut buf)?;
            buf.trim_end_matches('\n').to_string()
        } else {
            raw_clip
        };
        return run_send_bridge(&args.host, args.port, &token, BridgeCmd::Clipboard { text }).await;
    }

    if let Some(target_frames) = args.smoke_frames {
        return run_smoke_test(&args.host, args.port, &token, target_frames).await;
    }

    let (ev_tx, mut ev_rx) = mpsc::unbounded_channel::<NetEvent>();
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel::<WireMsg>();
    let (probe_tx, mut probe_rx) = mpsc::unbounded_channel::<Vec<(u16, Option<u128>)>>();
    net::spawn_net_task(args.host, args.port, token, ev_tx, cmd_rx);
    spawn_lab_probe(probe_tx.clone());

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let mut app = App::new();
    let res = run_ui_loop(&mut terminal, &mut app, &mut ev_rx, &cmd_tx, &probe_tx, &mut probe_rx).await;

    disable_raw_mode()?;
    execute!(
        terminal.backend_mut(),
        LeaveAlternateScreen,
        DisableMouseCapture
    )?;
    terminal.show_cursor()?;

    res
}

async fn run_send_bridge(
    host: &str,
    port: u16,
    token: &str,
    cmd: BridgeCmd,
) -> Result<(), Box<dyn std::error::Error>> {
    let (stream, _addr, _mode) = net::connect_preferred(host, port).await?;
    let (r, mut w) = stream.into_split();
    let mut lines = BufReader::new(r).lines();

    let auth = serde_json::to_string(&WireMsg::Auth {
        token: token.to_string(),
    })?;
    w.write_all(format!("{auth}\n").as_bytes()).await?;

    // Leer Ack de Auth
    let _ = tokio::time::timeout(Duration::from_secs(2), lines.next_line()).await;

    let msg = serde_json::to_string(&WireMsg::Bridge(cmd))?;
    w.write_all(format!("{msg}\n").as_bytes()).await?;

    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while tokio::time::Instant::now() < deadline {
        match tokio::time::timeout(Duration::from_secs(1), lines.next_line()).await {
            Ok(Ok(Some(line))) => {
                if let Ok(WireMsg::Ack { ok, message }) = serde_json::from_str::<WireMsg>(&line) {
                    if ok {
                        println!("{message}");
                        return Ok(());
                    } else {
                        eprintln!("{message}");
                        std::process::exit(2);
                    }
                }
            }
            _ => break,
        }
    }
    eprintln!("Timeout esperando confirmacion del puente");
    std::process::exit(2);
}

fn spawn_lab_probe(probe_tx: mpsc::UnboundedSender<Vec<(u16, Option<u128>)>>) {
    tokio::spawn(async move {
        let ports = [3001u16, 3002, 3003, 3099];
        let mut results = Vec::with_capacity(ports.len());
        for p in ports {
            let start = Instant::now();
            let lab_host = std::env::var("LILAS_LAB_HOST").unwrap_or_else(|_| "127.0.0.1".into());
            let addr = format!("{lab_host}:{p}");
            let ok = tokio::time::timeout(Duration::from_millis(900), TcpStream::connect(&addr))
                .await
                .map(|r| r.is_ok())
                .unwrap_or(false);
            results.push((p, if ok { Some(start.elapsed().as_millis()) } else { None }));
        }
        let _ = probe_tx.send(results);
    });
}

async fn run_smoke_test(
    host: &str,
    port: u16,
    token: &str,
    target_frames: usize,
) -> Result<(), Box<dyn std::error::Error>> {
    let (stream, addr, mode) = net::connect_preferred(host, port).await?;
    let (r, mut w) = stream.into_split();
    let auth = serde_json::to_string(&WireMsg::Auth {
        token: token.to_string(),
    })?;
    w.write_all(format!("{auth}\n").as_bytes()).await?;

    let mut lines = BufReader::new(r).lines();
    let mut count = 0usize;
    let mut last_source = String::new();
    let mut last_dtcs = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);

    while count < target_frames && tokio::time::Instant::now() < deadline {
        match tokio::time::timeout(Duration::from_secs(4), lines.next_line()).await {
            Ok(Ok(Some(line))) => {
                if let Ok(WireMsg::Telemetry(fr)) = serde_json::from_str::<WireMsg>(&line) {
                    count += 1;
                    last_source = fr.source;
                    if let Some(obd) = fr.obd {
                        last_dtcs = obd.dtcs.into_iter().map(|d| d.code).collect();
                    }
                } else if let Ok(WireMsg::Ack { ok: false, message }) =
                    serde_json::from_str::<WireMsg>(&line)
                {
                    return Err(format!("Auth rechazada: {message}").into());
                }
            }
            _ => break,
        }
    }

    if count >= target_frames {
        println!(
            "SMOKE_OK ADDR={addr} LINK_MODE={mode} FRAMES={count} SOURCE={last_source} DTCS={}",
            last_dtcs.join(",")
        );
        Ok(())
    } else {
        Err(format!("Solo se recibieron {count}/{target_frames} tramas desde {addr}").into())
    }
}

async fn run_ui_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut App,
    ev_rx: &mut mpsc::UnboundedReceiver<NetEvent>,
    cmd_tx: &mpsc::UnboundedSender<WireMsg>,
    probe_tx: &mpsc::UnboundedSender<Vec<(u16, Option<u128>)>>,
    probe_rx: &mut mpsc::UnboundedReceiver<Vec<(u16, Option<u128>)>>,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut last_health_tick = Instant::now();
    let mut dirty = true;
    let mut prev_recording = false;

    loop {
        if last_health_tick.elapsed() >= Duration::from_secs(2) {
            app.local_health = LocalHealth::collect();
            last_health_tick = Instant::now();
            dirty = true;
        }

        while let Ok(results) = probe_rx.try_recv() {
            for (port, lat) in results {
                if let Some(entry) = app.lab_ports.iter_mut().find(|e| e.0 == port) {
                    entry.2 = lat;
                }
            }
            dirty = true;
        }

        while let Ok(ev) = ev_rx.try_recv() {
            match ev {
                NetEvent::Connected { addr, mode } => {
                    app.connected = true;
                    app.peer_addr = addr;
                    app.link_mode = mode;
                    app.status_msg = "Conectado a lilas-daemon".into();
                    dirty = true;
                }
                NetEvent::Disconnected(reason) => {
                    app.connected = false;
                    app.link_mode = "RECONECTANDO...".into();
                    app.status_msg = reason;
                    dirty = true;
                }
                NetEvent::Message(msg) => {
                    let needs_redraw = match &msg {
                        WireMsg::Telemetry(fr) => {
                            let rec_changed = fr.recording != prev_recording;
                            prev_recording = fr.recording;
                            app.active_tab >= 2 || rec_changed
                        }
                        _ => true,
                    };
                    app.apply_wire(msg);
                    if needs_redraw {
                        dirty = true;
                    }
                }
            }
        }

        if dirty {
            terminal.draw(|f| ui::render(f, app))?;
            dirty = false;
        }

        if event::poll(Duration::from_millis(60))? {
            dirty = true;
            match event::read()? {
                Event::Key(key) => {
                    if app.editing_target {
                        match key.code {
                            KeyCode::Enter => {
                                let trimmed = app.target_input.trim().to_string();
                                if !trimmed.is_empty() {
                                    app.sec_target = trimmed;
                                    app.status_msg = format!("Objetivo actualizado: {}", app.sec_target);
                                }
                                app.editing_target = false;
                            }
                            KeyCode::Esc => {
                                app.editing_target = false;
                                app.status_msg = "Edicion cancelada".into();
                            }
                            KeyCode::Backspace => {
                                app.target_input.pop();
                            }
                            KeyCode::Char(ch) if app.target_input.len() < 180 => {
                                app.target_input.push(ch);
                            }
                            _ => {}
                        }
                        continue;
                    }

                    match key.code {
                        KeyCode::Char('q') | KeyCode::Esc => break,
                        KeyCode::Char('1') => app.active_tab = 0,
                        KeyCode::Char('2') => app.active_tab = 1,
                        KeyCode::Char('3') => app.active_tab = 2,
                        KeyCode::Char('4') => app.active_tab = 3,
                        KeyCode::Tab => app.active_tab = (app.active_tab + 1) % 4,
                        KeyCode::Char('i') | KeyCode::Up => {
                            if app.active_tab == 1 {
                                app.bridge_selected = app.bridge_selected.saturating_sub(1);
                            } else {
                                app.sec_follow = false;
                                app.sec_scroll = app.sec_scroll.saturating_sub(2);
                            }
                        }
                        KeyCode::Char('k') | KeyCode::Down => {
                            if app.active_tab == 1 {
                                let max_idx = app.bridge_history.len().saturating_sub(1);
                                app.bridge_selected = (app.bridge_selected + 1).min(max_idx);
                            } else {
                                app.sec_scroll = app.sec_scroll.saturating_add(2);
                            }
                        }
                        // Tab 0: SEC LAB
                        KeyCode::Char('t') if app.active_tab == 0 => {
                            app.sec_tool_idx = (app.sec_tool_idx + 1) % 9;
                            app.status_msg = format!("Herramienta: {}", app.sec_tool_name());
                        }
                        KeyCode::Char('o') if app.active_tab == 0 => {
                            app.next_sec_preset();
                        }
                        KeyCode::Char('/') if app.active_tab == 0 => {
                            app.editing_target = true;
                            app.target_input = app.sec_target.clone();
                        }
                        KeyCode::Char('s') if app.active_tab == 0 => {
                            app.sec_follow = true;
                            let spec = app.current_sec_spec();
                            app.status_msg = format!("Lanzando {} en lena...", app.sec_tool_name());
                            let _ = cmd_tx.send(WireMsg::SecStart(spec));
                        }
                        KeyCode::Char('K') if app.active_tab == 0 => {
                            app.status_msg = "Deteniendo escaneo en lena...".into();
                            let _ = cmd_tx.send(WireMsg::SecStop);
                        }
                        KeyCode::Char('c') if app.active_tab == 0 => {
                            app.sec_logs.clear();
                            app.sec_scroll = 0;
                            app.sec_follow = true;
                            app.status_msg = "Salida limpiada".into();
                        }
                        KeyCode::Char('w') if app.active_tab == 0 => match app.save_sec_logs_md() {
                            Ok(p) => app.status_msg = format!("Guardado: {}", p.display()),
                            Err(e) => app.status_msg = e,
                        },
                        KeyCode::Char('W') if app.active_tab == 0 => {
                            match app.sync_sec_logs_to_obsidian() {
                                Ok(msg) => app.status_msg = msg,
                                Err(e) => app.status_msg = e,
                            }
                        }
                        // Tab 1: BRIDGE & MEDIA
                        KeyCode::Char('a') if app.active_tab == 1 => {
                            app.bridge_auto_exec = !app.bridge_auto_exec;
                            app.status_msg = format!(
                                "Bridge Auto-Exec: {}",
                                if app.bridge_auto_exec { "ON" } else { "OFF" }
                            );
                        }
                        KeyCode::Char('v') if app.active_tab == 1 => match bridge::read_local_clipboard() {
                            Ok(text) => {
                                let _ = cmd_tx.send(WireMsg::Bridge(BridgeCmd::Clipboard { text }));
                                app.status_msg = "Portapapeles enviado a lena".into();
                            }
                            Err(e) => app.status_msg = e,
                        },
                        KeyCode::Char('u') if app.active_tab == 1 => match bridge::read_local_clipboard() {
                            Ok(url) => app.record_bridge(BridgeCmd::PlayVideo { url }, true),
                            Err(e) => app.status_msg = e,
                        },
                        KeyCode::Char('m') if app.active_tab == 1 => match bridge::read_local_clipboard() {
                            Ok(url) => app.record_bridge(BridgeCmd::PlayAudio { url }, true),
                            Err(e) => app.status_msg = e,
                        },
                        KeyCode::Enter if app.active_tab == 1 => {
                            if let Some((cmd, _)) = app.bridge_history.get(app.bridge_selected).cloned() {
                                let res = bridge::execute_bridge_cmd(&cmd);
                                app.status_msg = res;
                            }
                        }
                        // Tab 2: MALLA & NODOS
                        KeyCode::Char('l') if app.active_tab == 2 => {
                            app.status_msg = "Sondeando puertos lab lab-host...".into();
                            spawn_lab_probe(probe_tx.clone());
                        }
                        // Tab 3: OBD-II / MOTO
                        KeyCode::Char('d') if app.active_tab == 3 => {
                            let _ = cmd_tx.send(WireMsg::Control(ControlCmd::ReadDtc));
                        }
                        KeyCode::Char('r') if app.active_tab == 3 => {
                            let _ = cmd_tx.send(WireMsg::Control(ControlCmd::ToggleRecord));
                        }
                        KeyCode::Char('x') if app.active_tab == 3 => {
                            let _ = cmd_tx.send(WireMsg::Control(ControlCmd::ExportMarkdown));
                        }
                        KeyCode::Char('p') if app.active_tab == 3 => {
                            let prof = app.next_profile();
                            let _ = cmd_tx.send(WireMsg::Control(ControlCmd::SwitchProfile {
                                profile: prof,
                            }));
                        }
                        _ => {}
                    }
                }
                Event::Mouse(m) => match m.kind {
                    MouseEventKind::Down(MouseButton::Left) if m.row <= 2 => {
                        if m.column < 15 {
                            app.active_tab = 0;
                        } else if m.column < 29 {
                            app.active_tab = 1;
                        } else if m.column < 42 {
                            app.active_tab = 2;
                        } else if m.column < 58 {
                            app.active_tab = 3;
                        }
                    }
                    MouseEventKind::ScrollDown => {
                        app.sec_scroll = app.sec_scroll.saturating_add(3);
                    }
                    MouseEventKind::ScrollUp => {
                        app.sec_follow = false;
                        app.sec_scroll = app.sec_scroll.saturating_sub(3);
                    }
                    _ => {}
                },
                _ => {}
            }
        }
    }
    Ok(())
}
