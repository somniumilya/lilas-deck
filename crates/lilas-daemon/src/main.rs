mod health;
mod recorder;
mod sec_runner;
mod transport;

use clap::Parser;
use lilas_proto::obd::evaluate_jetta_checklist;
use lilas_proto::{BridgeCmd, ControlCmd, SecJobEvent, TelemetryFrame, WireMsg};
use recorder::SessionRecorder;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{broadcast, Mutex};
use tokio::task::JoinHandle;
use transport::{SampleData, TransportBackend};

static NEXT_CLIENT_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Parser, Debug)]
#[command(name = "lilas-daemon", version, about = "Motor de telemetria OBD-II/Moto/Sec para lena")]
struct Args {
    /// Direccion de escucha TCP (ej: 0.0.0.0:7700)
    #[arg(long, default_value = "0.0.0.0:7700")]
    bind: String,

    /// Origen OBD: sim:jetta-ok | sim:jetta-vacuo | sim:infiniti-tcm | sim:blast125 | tcp://127.0.0.1:35000
    #[arg(long, default_value = "sim:jetta-ok")]
    obd: String,

    /// Ruta al token compartido (chmod 600)
    #[arg(long)]
    token_file: Option<PathBuf>,

    /// Intervalo de muestreo en ms
    #[arg(long, default_value_t = 200)]
    interval_ms: u64,
}

fn default_home_path(rel: &str) -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    PathBuf::from(home).join(rel)
}

fn load_token(custom: Option<PathBuf>) -> String {
    let path = custom.unwrap_or_else(|| default_home_path(".config/lilas/token"));
    match fs::read_to_string(&path) {
        Ok(s) if !s.trim().is_empty() => s.trim().to_string(),
        _ => {
            eprintln!(
                "AVISO: no se pudo leer {}, usando token de desarrollo por defecto",
                path.display()
            );
            "lilas-dev-token".to_string()
        }
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

struct SharedState {
    backend: TransportBackend,
    recorder: SessionRecorder,
    force_dtc_read: bool,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();
    let expected_token = Arc::new(load_token(args.token_file));
    let sessions_dir = default_home_path(".local/share/lilas/sessions");

    let state = Arc::new(Mutex::new(SharedState {
        backend: TransportBackend::from_spec(&args.obd),
        recorder: SessionRecorder::new(sessions_dir),
        force_dtc_read: true,
    }));
    let active_sec_job: Arc<Mutex<Option<JoinHandle<()>>>> = Arc::new(Mutex::new(None));

    let (tx, _rx) = broadcast::channel::<(u64, WireMsg)>(128);

    // Tarea de muestreo continuo y broadcast a todos los clientes conectados
    let poll_state = Arc::clone(&state);
    let poll_tx = tx.clone();
    let interval_ms = args.interval_ms.max(80);
    tokio::spawn(async move {
        let mut tick = 0u64;
        let mut cached_health = health::collect_node_health("LAN/Tailscale");
        loop {
            tick = tick.wrapping_add(1);
            if tick.is_multiple_of(25) {
                cached_health = health::collect_node_health("LAN/Tailscale");
            }
            let frame = {
                let mut st = poll_state.lock().await;
                let read_dtcs = st.force_dtc_read || tick.is_multiple_of(25);
                st.force_dtc_read = false;
                let sample = st.backend.sample(read_dtcs).await;
                let source = st.backend.label();
                let recording = st.recorder.is_recording();

                let (obd, moto, checklist, alerts) = match sample {
                    SampleData::Obd(o) => {
                        let (chk, al) = evaluate_jetta_checklist(&o);
                        (Some(o), None, chk, al)
                    }
                    SampleData::Moto(m) => (None, Some(m), Vec::new(), Vec::new()),
                };

                let frame = TelemetryFrame {
                    ts_ms: now_ms(),
                    source,
                    recording,
                    obd,
                    moto,
                    node: cached_health.clone(),
                    checklist,
                    alerts,
                };
                st.recorder.record_frame(&frame);
                frame
            };

            let _ = poll_tx.send((0, WireMsg::Telemetry(frame)));
            tokio::time::sleep(Duration::from_millis(interval_ms)).await;
        }
    });

    let listener = TcpListener::bind(&args.bind).await?;
    eprintln!(
        "lilas-daemon v{} escuchando en {} (origen: {})",
        env!("CARGO_PKG_VERSION"),
        args.bind,
        args.obd
    );

    loop {
        let (socket, peer) = listener.accept().await?;
        let token = Arc::clone(&expected_token);
        let st = Arc::clone(&state);
        let sec_job = Arc::clone(&active_sec_job);
        let btx = tx.clone();
        let brx = tx.subscribe();
        let client_id = NEXT_CLIENT_ID.fetch_add(1, Ordering::Relaxed);
        tokio::spawn(async move {
            if let Err(e) = handle_client(socket, client_id, token, st, sec_job, btx, brx).await {
                eprintln!("[{peer}] desconectado: {e}");
            }
        });
    }
}

async fn send_wire<W: AsyncWriteExt + Unpin>(writer: &mut W, msg: &WireMsg) -> Result<(), String> {
    let line = serde_json::to_string(msg).map_err(|e| e.to_string())?;
    writer
        .write_all(format!("{line}\n").as_bytes())
        .await
        .map_err(|e| e.to_string())
}

async fn handle_client(
    socket: TcpStream,
    client_id: u64,
    expected_token: Arc<String>,
    state: Arc<Mutex<SharedState>>,
    active_sec_job: Arc<Mutex<Option<JoinHandle<()>>>>,
    tx: broadcast::Sender<(u64, WireMsg)>,
    mut rx: broadcast::Receiver<(u64, WireMsg)>,
) -> Result<(), String> {
    let (read_half, mut write_half) = socket.into_split();
    let mut lines = BufReader::new(read_half).lines();

    // Primer frame obligatorio: Auth
    let first = tokio::time::timeout(Duration::from_secs(5), lines.next_line())
        .await
        .map_err(|_| "Timeout esperando Auth".to_string())?
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "Conexion cerrada sin Auth".to_string())?;

    let authed = matches!(
        serde_json::from_str::<WireMsg>(&first),
        Ok(WireMsg::Auth { token }) if token == *expected_token
    );
    if !authed {
        let _ = send_wire(
            &mut write_half,
            &WireMsg::Ack {
                ok: false,
                message: "Token invalido".into(),
            },
        )
        .await;
        return Err("Token invalido".into());
    }

    send_wire(
        &mut write_half,
        &WireMsg::Ack {
            ok: true,
            message: "Autenticado en lilas-daemon".into(),
        },
    )
    .await?;

    loop {
        tokio::select! {
            bmsg = rx.recv() => {
                match bmsg {
                    Ok((origin_id, msg)) => {
                        if origin_id == client_id {
                            continue;
                        }
                        send_wire(&mut write_half, &msg).await?;
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                }
            }
            incoming = lines.next_line() => {
                match incoming {
                    Ok(Some(line)) => {
                        if let Ok(msg) = serde_json::from_str::<WireMsg>(&line) {
                            match msg {
                                WireMsg::Control(cmd) => {
                                    let reply = handle_control(cmd, &state).await;
                                    send_wire(&mut write_half, &WireMsg::Ack { ok: true, message: reply }).await?;
                                }
                                WireMsg::SecStart(spec) => {
                                    let mut guard = active_sec_job.lock().await;
                                    if let Some(prev) = guard.take() {
                                        if !prev.is_finished() {
                                            prev.abort();
                                            let _ = tx.send((
                                                0,
                                                WireMsg::SecEvent(SecJobEvent {
                                                    ts_ms: now_ms(),
                                                    tool: "sec".into(),
                                                    line: "<<< Escaneo previo cancelado por nueva solicitud".into(),
                                                    done: true,
                                                }),
                                            ));
                                        }
                                    }
                                    *guard = Some(sec_runner::spawn_sec_job(spec, tx.clone()));
                                }
                                WireMsg::SecStop => {
                                    let mut guard = active_sec_job.lock().await;
                                    let stopped = if let Some(prev) = guard.take() {
                                        if !prev.is_finished() {
                                            prev.abort();
                                            true
                                        } else {
                                            false
                                        }
                                    } else {
                                        false
                                    };
                                    if stopped {
                                        let _ = tx.send((
                                            0,
                                            WireMsg::SecEvent(SecJobEvent {
                                                ts_ms: now_ms(),
                                                tool: "sec".into(),
                                                line: "<<< Escaneo cancelado por usuario".into(),
                                                done: true,
                                            }),
                                        ));
                                        send_wire(&mut write_half, &WireMsg::Ack { ok: true, message: "Escaneo cancelado".into() }).await?;
                                    } else {
                                        send_wire(&mut write_half, &WireMsg::Ack { ok: true, message: "No habia escaneo activo".into() }).await?;
                                    }
                                }
                                WireMsg::Bridge(bcmd) => {
                                    if let BridgeCmd::Clipboard { ref text } = bcmd {
                                        let clip_txt = text.clone();
                                        tokio::spawn(async move {
                                            use std::process::Stdio;
                                            if let Ok(mut child) = tokio::process::Command::new("xclip")
                                                .args(["-selection", "clipboard"])
                                                .env("DISPLAY", ":1")
                                                .stdin(Stdio::piped())
                                                .stdout(Stdio::null())
                                                .stderr(Stdio::null())
                                                .spawn()
                                            {
                                                if let Some(mut stdin) = child.stdin.take() {
                                                    let _ = stdin.write_all(clip_txt.as_bytes()).await;
                                                }
                                                let _ = child.wait().await;
                                            }
                                        });
                                    }
                                    let receivers = tx.receiver_count();
                                    let _ = tx.send((client_id, WireMsg::Bridge(bcmd)));
                                    let delivered = receivers > 1;
                                    let msg = if delivered {
                                        "Bridge entregado a TUI activa".into()
                                    } else {
                                        "Sin TUI conectada".into()
                                    };
                                    send_wire(&mut write_half, &WireMsg::Ack { ok: delivered, message: msg }).await?;
                                }
                                _ => {}
                            }
                        }
                    }
                    Ok(None) => break,
                    Err(e) => return Err(e.to_string()),
                }
            }
        }
    }
    Ok(())
}

async fn handle_control(cmd: ControlCmd, state: &Arc<Mutex<SharedState>>) -> String {
    let mut st = state.lock().await;
    match cmd {
        ControlCmd::ReadDtc => {
            st.force_dtc_read = true;
            "Lectura de DTCs solicitada".into()
        }
        ControlCmd::ClearDtc => st.backend.clear_dtcs().await,
        ControlCmd::ToggleRecord => st.recorder.toggle(),
        ControlCmd::ExportMarkdown => match st.recorder.export_last_markdown() {
            Ok(p) => format!("Reporte Markdown exportado: {}", p.display()),
            Err(e) => e,
        },
        ControlCmd::SwitchProfile { profile } => {
            st.backend.switch_profile(&profile);
            st.force_dtc_read = true;
            format!("Perfil activo: {}", st.backend.label())
        }
    }
}
