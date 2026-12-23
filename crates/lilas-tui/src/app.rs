use crate::bridge;
use crate::local_health::LocalHealth;
use lilas_proto::{BridgeCmd, SecJobEvent, SecJobSpec, SecTool, TelemetryFrame, WireMsg};
use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

const PROFILES: [&str; 4] = ["jetta-ok", "jetta-vacuo", "infiniti-tcm", "blast125"];

const SEC_PRESETS: [&str; 6] = [
    "127.0.0.1",
    "http://127.0.0.1:3001",
    "http://127.0.0.1:3002",
    "http://127.0.0.1:3003",
    "/home/poco/sec-lab/challenges/fake_ecu_fw.bin",
    "/home/poco/sec-lab/challenges/inspect_me",
];

pub struct App {
    pub active_tab: usize,
    pub connected: bool,
    pub link_mode: String,
    pub peer_addr: String,
    pub status_msg: String,
    pub last_frame: Option<TelemetryFrame>,
    pub local_health: LocalHealth,
    pub rpm_history: VecDeque<u64>,
    pub ltft_history: VecDeque<u64>,
    pub sec_logs: Vec<String>,
    pub sec_scroll: u16,
    pub sec_follow: bool,
    pub sec_view_height: u16,
    pub sec_tool_idx: usize,
    pub sec_preset_idx: usize,
    pub sec_target: String,
    pub editing_target: bool,
    pub target_input: String,
    pub bridge_auto_exec: bool,
    pub bridge_selected: usize,
    pub bridge_history: Vec<(BridgeCmd, String)>,
    pub lab_ports: Vec<(u16, &'static str, Option<u128>)>,
    pub profile_idx: usize,
}

impl App {
    pub fn new() -> Self {
        Self {
            active_tab: 0,
            connected: false,
            link_mode: "BUSCANDO...".into(),
            peer_addr: "-".into(),
            status_msg: "Conectando a lilas-daemon...".into(),
            last_frame: None,
            local_health: LocalHealth::collect(),
            rpm_history: VecDeque::with_capacity(64),
            ltft_history: VecDeque::with_capacity(64),
            sec_logs: vec![
                "Default lab target: configure via LILAS_LAB_HOST (default 127.0.0.1, ports 3001-3003, 3099)".into(),
                "Teclas: [t] herramienta  [o] preset  [/] editar objetivo  [s] ejecutar  [K] detener  [w] .md  [c] limpiar".into(),
            ],
            sec_scroll: 0,
            sec_follow: true,
            sec_view_height: 20,
            sec_tool_idx: 0,
            sec_preset_idx: 0,
            sec_target: SEC_PRESETS[0].into(),
            editing_target: false,
            target_input: String::new(),
            bridge_auto_exec: true,
            bridge_selected: 0,
            bridge_history: Vec::new(),
            lab_ports: vec![
                (3001, "OWASP Juice Shop (HTTP)", None),
                (3002, "DVWA (HTTP)", None),
                (3003, "Lila Service (HTTP)", None),
                (3099, "Lila Service (TCP Banner)", None),
            ],
            profile_idx: 0,
        }
    }

    pub fn next_profile(&mut self) -> String {
        self.profile_idx = (self.profile_idx + 1) % PROFILES.len();
        format!("sim:{}", PROFILES[self.profile_idx])
    }

    pub fn next_sec_preset(&mut self) {
        self.sec_preset_idx = (self.sec_preset_idx + 1) % SEC_PRESETS.len();
        self.sec_target = SEC_PRESETS[self.sec_preset_idx].to_string();
        self.status_msg = format!("Objetivo: {}", self.sec_target);
    }

    pub fn current_sec_spec(&self) -> SecJobSpec {
        match self.sec_tool_idx % 9 {
            0 => SecJobSpec {
                tool: SecTool::NmapFast,
                target: self.sec_target.clone(),
                extra: Some("3001,3002,3003,3099".into()),
            },
            1 => SecJobSpec {
                tool: SecTool::Gobuster,
                target: self.sec_target.clone(),
                extra: Some("/home/poco/wordlists/web-common.txt".into()),
            },
            2 => SecJobSpec {
                tool: SecTool::Ffuf,
                target: self.sec_target.clone(),
                extra: Some("/home/poco/wordlists/web-common.txt".into()),
            },
            3 => SecJobSpec {
                tool: SecTool::Nikto,
                target: self.sec_target.clone(),
                extra: None,
            },
            4 => SecJobSpec {
                tool: SecTool::HttpHeaders,
                target: self.sec_target.clone(),
                extra: None,
            },
            5 => SecJobSpec {
                tool: SecTool::DigDns,
                target: self.sec_target.clone(),
                extra: None,
            },
            6 => SecJobSpec {
                tool: SecTool::Whois,
                target: self.sec_target.clone(),
                extra: None,
            },
            7 => SecJobSpec {
                tool: SecTool::BinwalkInfo,
                target: self.sec_target.clone(),
                extra: None,
            },
            _ => SecJobSpec {
                tool: SecTool::BinaryInspect,
                target: self.sec_target.clone(),
                extra: None,
            },
        }
    }

    pub fn sec_tool_name(&self) -> &'static str {
        match self.sec_tool_idx % 9 {
            0 => "nmap -sT -sV",
            1 => "gobuster dir",
            2 => "ffuf (web fuzz)",
            3 => "nikto",
            4 => "curl -i (headers)",
            5 => "dig (DNS)",
            6 => "whois",
            7 => "binwalk (firmware)",
            _ => "rabin2 -I (ELF)",
        }
    }

    pub fn save_sec_logs_md(&self) -> Result<PathBuf, String> {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
        let dir = PathBuf::from(home).join(".local/share/lilas/sec-reports");
        fs::create_dir_all(&dir).map_err(|e| format!("Error creando dir: {e}"))?;
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let path = dir.join(format!("scan_{ts}.md"));
        let mut out = format!(
            "# Reporte Sec Lab (`lilas-deck`)\n\n- **Herramienta:** `{}`\n- **Objetivo:** `{}`\n\n```text\n",
            self.sec_tool_name(),
            self.sec_target
        );
        for line in &self.sec_logs {
            out.push_str(line);
            out.push('\n');
        }
        out.push_str("```\n");
        fs::write(&path, out).map_err(|e| format!("Error escribiendo reporte: {e}"))?;
        Ok(path)
    }

    pub fn sync_sec_logs_to_obsidian(&self) -> Result<String, String> {
        let path = self.save_sec_logs_md()?;
        let fname = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("scan.md")
            .to_string();
        let remote = match std::env::var("LILAS_REPORT_REMOTE") {
            Ok(v) if !v.trim().is_empty() => v,
            _ => return Err("Define LILAS_REPORT_REMOTE=host:/ruta/reportes para sincronizar".into()),
        };
        let (host, dir) = remote
            .split_once(':')
            .ok_or_else(|| "LILAS_REPORT_REMOTE debe tener formato host:/ruta".to_string())?;
        let host_s = host.to_string();
        let dir_s = dir.to_string();
        let dst = format!("{host}:{dir}/{fname}");
        let path_clone = path.clone();
        std::thread::spawn(move || {
            let _ = std::process::Command::new("ssh")
                .args(["-o", "ConnectTimeout=5", &host_s, &format!("mkdir -p {dir_s}")])
                .status();
            let _ = std::process::Command::new("scp")
                .args(["-o", "ConnectTimeout=6"])
                .arg(&path_clone)
                .arg(&dst)
                .status();
        });
        Ok(format!("Enviando reporte remoto: {fname}"))
    }

    pub fn record_bridge(&mut self, cmd: BridgeCmd, execute_now: bool) {
        let result = if execute_now {
            bridge::execute_bridge_cmd(&cmd)
        } else {
            "En cola (Auto-Exec OFF)".into()
        };
        self.status_msg = result.clone();
        self.bridge_history.push((cmd, result));
        if self.bridge_history.len() > 100 {
            self.bridge_history.remove(0);
        }
        self.bridge_selected = self.bridge_history.len().saturating_sub(1);
    }

    pub fn apply_wire(&mut self, msg: WireMsg) {
        match msg {
            WireMsg::Ack { ok, message } => {
                self.status_msg = if ok {
                    format!("OK: {message}")
                } else {
                    format!("ERR: {message}")
                };
            }
            WireMsg::Telemetry(frame) => {
                if let Some(ref obd) = frame.obd {
                    if self.rpm_history.len() >= 60 {
                        self.rpm_history.pop_front();
                    }
                    self.rpm_history.push_back(obd.rpm.clamp(0.0, 9000.0) as u64);

                    if self.ltft_history.len() >= 60 {
                        self.ltft_history.pop_front();
                    }
                    let norm_ltft = ((obd.ltft_pct + 25.0).clamp(0.0, 50.0) * 2.0) as u64;
                    self.ltft_history.push_back(norm_ltft);
                } else if let Some(ref moto) = frame.moto {
                    if self.rpm_history.len() >= 60 {
                        self.rpm_history.pop_front();
                    }
                    self.rpm_history.push_back(moto.rpm as u64);
                }
                self.last_frame = Some(frame);
            }
            WireMsg::SecEvent(SecJobEvent { tool, line, .. }) => {
                self.sec_logs.push(format!("[{tool}] {line}"));
                if self.sec_logs.len() > 400 {
                    self.sec_logs.remove(0);
                }
                if self.sec_follow {
                    let h = self.sec_view_height.max(6) as usize;
                    self.sec_scroll = self.sec_logs.len().saturating_sub(h) as u16;
                }
            }
            WireMsg::Bridge(cmd) => {
                let auto = self.bridge_auto_exec;
                self.record_bridge(cmd, auto);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_and_sec_follow_work() {
        let mut app = App::new();
        assert_eq!(app.sec_target, "127.0.0.1");
        app.next_sec_preset();
        assert_eq!(app.sec_target, "http://127.0.0.1:3001");

        app.sec_view_height = 10;
        app.sec_follow = false;
        app.sec_scroll = 0;
        for i in 0..20 {
            app.apply_wire(WireMsg::SecEvent(SecJobEvent {
                ts_ms: i,
                tool: "ffuf".into(),
                line: format!("line {i}"),
                done: false,
            }));
        }
        assert_eq!(app.sec_scroll, 0);

        app.sec_follow = true;
        app.apply_wire(WireMsg::SecEvent(SecJobEvent {
            ts_ms: 99,
            tool: "ffuf".into(),
            line: "tail".into(),
            done: true,
        }));
        assert!(app.sec_scroll > 0);
    }

    #[test]
    fn local_health_battery_badge_formats() {
        let lh = LocalHealth {
            hostname: "alice".into(),
            load_1m: 0.4,
            mem_used_mb: 500,
            mem_total_mb: 1948,
            battery_pct: Some(85),
            battery_status: "Charging".into(),
        };
        assert_eq!(lh.battery_badge(), "CHR 85%");
    }
}
