use lilas_proto::WireMsg;
use std::fs;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::mpsc;

#[derive(Debug, Clone)]
pub enum NetEvent {
    Connected { addr: String, mode: String },
    Disconnected(String),
    Message(WireMsg),
}

/// Lee el gateway por defecto desde /proc/net/route (sin invocar subprocesos).
pub fn default_gateway_ipv4() -> Option<String> {
    let txt = fs::read_to_string("/proc/net/route").ok()?;
    for line in txt.lines().skip(1) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() >= 3 && cols[1] == "00000000" {
            if let Ok(hex_gw) = u32::from_str_radix(cols[2], 16) {
                let ip = Ipv4Addr::from(hex_gw.to_le_bytes());
                if !ip.is_unspecified() {
                    return Some(ip.to_string());
                }
            }
        }
    }
    None
}

fn read_lan_host_hint() -> Option<String> {
    let home = std::env::var("HOME").ok()?;
    let path = PathBuf::from(home).join(".config/lilas/lan_host");
    let raw = fs::read_to_string(path).ok()?;
    raw.lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#'))
        .map(ToString::to_string)
}

pub async fn connect_preferred(host_opt: &str, port: u16) -> Result<(TcpStream, String, String), String> {
    if host_opt != "auto" {
        let addr = format!("{host_opt}:{port}");
        let stream = tokio::time::timeout(Duration::from_secs(2), TcpStream::connect(&addr))
            .await
            .map_err(|_| format!("Timeout conectando a {addr}"))?
            .map_err(|e| format!("Error conectando a {addr}: {e}"))?;
        let mode = if host_opt.starts_with("192.168.") || host_opt == "127.0.0.1" {
            "LAN DIRECTO · 0 DATOS".to_string()
        } else {
            "DIRECTO".to_string()
        };
        return Ok((stream, addr, mode));
    }

    // 1. Prioridad LAN directa (gateway del hotspot de lena -> 0 datos moviles)
    if let Some(gw) = default_gateway_ipv4() {
        let addr = format!("{gw}:{port}");
        if let Ok(Ok(stream)) = tokio::time::timeout(Duration::from_millis(700), TcpStream::connect(&addr)).await {
            return Ok((stream, addr, "LAN DIRECTO · 0 DATOS".to_string()));
        }
    }

    // 1b. Hint opcional de IP LAN fija (~/.config/lilas/lan_host) para Wi-Fi compartido
    if let Some(lan_ip) = read_lan_host_hint() {
        let addr = format!("{lan_ip}:{port}");
        if let Ok(Ok(stream)) = tokio::time::timeout(Duration::from_millis(600), TcpStream::connect(&addr)).await {
            return Ok((stream, addr, "LAN DIRECTO · 0 DATOS".to_string()));
        }
    }

    // 2. Fallback Tailscale hacia lena
    let ts_host = std::env::var("LILAS_DAEMON_HOST").unwrap_or_else(|_| "127.0.0.1".into());
    let ts_addr = format!("{ts_host}:{port}");
    if let Ok(Ok(stream)) = tokio::time::timeout(Duration::from_secs(2), TcpStream::connect(&ts_addr)).await {
        return Ok((stream, ts_addr, "TAILSCALE".to_string()));
    }

    // 3. Fallback local (util cuando lilas-tui corre en la misma maquina que lilas-daemon)
    let local_addr = format!("127.0.0.1:{port}");
    let stream = tokio::time::timeout(Duration::from_secs(1), TcpStream::connect(&local_addr))
        .await
        .map_err(|_| "No se encontro lilas-daemon (LAN / Tailscale / local)".to_string())?
        .map_err(|e| format!("Sin conexion a lilas-daemon: {e}"))?;
    Ok((stream, local_addr, "LOCAL".to_string()))
}

pub fn spawn_net_task(
    host_opt: String,
    port: u16,
    token: String,
    ev_tx: mpsc::UnboundedSender<NetEvent>,
    mut cmd_rx: mpsc::UnboundedReceiver<WireMsg>,
) {
    tokio::spawn(async move {
        loop {
            match connect_preferred(&host_opt, port).await {
                Ok((stream, addr, mode)) => {
                    let (r, mut w) = stream.into_split();
                    let auth = WireMsg::Auth { token: token.clone() };
                    let Ok(auth_line) = serde_json::to_string(&auth) else {
                        break;
                    };
                    if w.write_all(format!("{auth_line}\n").as_bytes()).await.is_err() {
                        let _ = ev_tx.send(NetEvent::Disconnected("Error enviando Auth".into()));
                        tokio::time::sleep(Duration::from_secs(2)).await;
                        continue;
                    }
                    let _ = ev_tx.send(NetEvent::Connected { addr, mode });

                    let mut lines = BufReader::new(r).lines();
                    loop {
                        tokio::select! {
                            line = lines.next_line() => {
                                match line {
                                    Ok(Some(txt)) => {
                                        if let Ok(msg) = serde_json::from_str::<WireMsg>(&txt) {
                                            let _ = ev_tx.send(NetEvent::Message(msg));
                                        }
                                    }
                                    Ok(None) => {
                                        let _ = ev_tx.send(NetEvent::Disconnected("Conexion cerrada por daemon".into()));
                                        break;
                                    }
                                    Err(e) => {
                                        let _ = ev_tx.send(NetEvent::Disconnected(format!("Error lectura: {e}")));
                                        break;
                                    }
                                }
                            }
                            Some(cmd) = cmd_rx.recv() => {
                                if let Ok(txt) = serde_json::to_string(&cmd) {
                                    if w.write_all(format!("{txt}\n").as_bytes()).await.is_err() {
                                        let _ = ev_tx.send(NetEvent::Disconnected("Error enviando comando".into()));
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
                Err(e) => {
                    let _ = ev_tx.send(NetEvent::Disconnected(e));
                }
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    });
}
