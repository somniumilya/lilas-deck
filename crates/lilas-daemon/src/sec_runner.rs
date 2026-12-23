use lilas_proto::{SecJobEvent, SecJobSpec, SecTool, WireMsg};
use std::process::Stdio;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::broadcast;

const SEC_JOB_TIMEOUT_SECS: u64 = 90;

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn sanitize_target(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 220 {
        return None;
    }
    if trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | ':' | '/' | '-' | '_' | '~'))
    {
        Some(trimmed.to_string())
    } else {
        None
    }
}

pub fn sanitize_extra(tool: SecTool, raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    match tool {
        SecTool::NmapFast => {
            if trimmed.len() <= 64
                && trimmed
                    .chars()
                    .all(|c| c.is_ascii_digit() || matches!(c, ',' | '-'))
            {
                Some(trimmed.to_string())
            } else {
                None
            }
        }
        SecTool::Gobuster | SecTool::Ffuf => {
            if trimmed.len() <= 200
                && !trimmed.contains("..")
                && (trimmed.starts_with("/home/poco/wordlists/")
                    || trimmed.starts_with("/usr/share/"))
                && trimmed
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '-' | '_'))
            {
                Some(trimmed.to_string())
            } else {
                None
            }
        }
        _ => None,
    }
}

pub fn extract_host(raw: &str) -> String {
    let no_scheme = raw
        .trim()
        .strip_prefix("http://")
        .or_else(|| raw.trim().strip_prefix("https://"))
        .unwrap_or(raw.trim());
    let host_port = no_scheme.split('/').next().unwrap_or(no_scheme);
    host_port.split(':').next().unwrap_or(host_port).to_string()
}

pub fn normalize_http_url(raw: &str, default_port: u16) -> String {
    let t = raw.trim().trim_end_matches('/');
    if t.starts_with("http://") || t.starts_with("https://") {
        t.to_string()
    } else if t.contains(':') {
        format!("http://{t}")
    } else {
        format!("http://{t}:{default_port}")
    }
}

fn resolve_challenge_path(raw: &str, default_path: &str) -> String {
    let t = raw.trim();
    if t.starts_with('/') {
        t.to_string()
    } else if let Some(rest) = t.strip_prefix("~/") {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/home/poco".into());
        format!("{home}/{rest}")
    } else {
        default_path.to_string()
    }
}

pub fn spawn_sec_job(
    spec: SecJobSpec,
    tx: broadcast::Sender<(u64, WireMsg)>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let Some(target) = sanitize_target(&spec.target) else {
            let _ = tx.send((
                0,
                WireMsg::SecEvent(SecJobEvent {
                    ts_ms: now_ms(),
                    tool: format!("{:?}", spec.tool),
                    line: "Objetivo rechazado por validacion de seguridad".to_string(),
                    done: true,
                }),
            ));
            return;
        };

        let safe_extra = spec
            .extra
            .as_deref()
            .and_then(|e| sanitize_extra(spec.tool, e));

        let (bin, args, label): (&str, Vec<String>, &str) = match spec.tool {
            SecTool::NmapFast => (
                "nmap",
                vec![
                    "-sT".into(),
                    "-Pn".into(),
                    "-sV".into(),
                    "-p".into(),
                    safe_extra.unwrap_or_else(|| "3001,3002,3003,3099".into()),
                    extract_host(&target),
                ],
                "nmap",
            ),
            SecTool::Gobuster => {
                let wordlist = safe_extra
                    .unwrap_or_else(|| "/home/poco/wordlists/web-common.txt".into());
                (
                    "gobuster",
                    vec![
                        "dir".into(),
                        "-u".into(),
                        normalize_http_url(&target, 3003),
                        "-w".into(),
                        wordlist,
                        "-q".into(),
                        "--no-error".into(),
                    ],
                    "gobuster",
                )
            }
            SecTool::Ffuf => {
                let wordlist = safe_extra
                    .unwrap_or_else(|| "/home/poco/wordlists/web-common.txt".into());
                let base = normalize_http_url(&target, 3003);
                (
                    "ffuf",
                    vec![
                        "-u".into(),
                        format!("{base}/FUZZ"),
                        "-w".into(),
                        wordlist,
                        "-mc".into(),
                        "200,204,301,302,307,401,403".into(),
                        "-s".into(),
                    ],
                    "ffuf",
                )
            }
            SecTool::Nikto => (
                "nikto",
                vec![
                    "-h".into(),
                    normalize_http_url(&target, 3003),
                    "-maxtime".into(),
                    "25s".into(),
                ],
                "nikto",
            ),
            SecTool::HttpHeaders => (
                "curl",
                vec![
                    "-i".into(),
                    "-sS".into(),
                    "--max-time".into(),
                    "8".into(),
                    normalize_http_url(&target, 3003),
                ],
                "curl",
            ),
            SecTool::DigDns => (
                "dig",
                vec![
                    "+noall".into(),
                    "+answer".into(),
                    "+authority".into(),
                    extract_host(&target),
                ],
                "dig",
            ),
            SecTool::Whois => ("whois", vec![extract_host(&target)], "whois"),
            SecTool::BinwalkInfo => {
                let path = resolve_challenge_path(
                    &target,
                    "/home/poco/sec-lab/challenges/fake_ecu_fw.bin",
                );
                ("binwalk", vec![path], "binwalk")
            }
            SecTool::BinaryInspect => {
                let path = resolve_challenge_path(
                    &target,
                    "/home/poco/sec-lab/challenges/inspect_me",
                );
                ("rabin2", vec!["-I".into(), path], "rabin2")
            }
        };

        let _ = tx.send((
            0,
            WireMsg::SecEvent(SecJobEvent {
                ts_ms: now_ms(),
                tool: label.to_string(),
                line: format!(">>> Iniciando {bin} {}", args.join(" ")),
                done: false,
            }),
        ));

        let child = Command::new(bin)
            .args(&args)
            .kill_on_drop(true)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();

        let mut child = match child {
            Ok(c) => c,
            Err(e) => {
                let _ = tx.send((
                    0,
                    WireMsg::SecEvent(SecJobEvent {
                        ts_ms: now_ms(),
                        tool: label.to_string(),
                        line: format!("Error lanzando {bin}: {e}"),
                        done: true,
                    }),
                ));
                return;
            }
        };

        let out_handle = child.stdout.take().map(|stdout| {
            let tx_out = tx.clone();
            let lbl = label.to_string();
            tokio::spawn(async move {
                let mut reader = BufReader::new(stdout).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    let _ = tx_out.send((
                        0,
                        WireMsg::SecEvent(SecJobEvent {
                            ts_ms: now_ms(),
                            tool: lbl.clone(),
                            line,
                            done: false,
                        }),
                    ));
                }
            })
        });

        let err_handle = child.stderr.take().map(|stderr| {
            let tx_err = tx.clone();
            let lbl = label.to_string();
            tokio::spawn(async move {
                let mut reader = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    if !line.trim().is_empty() {
                        let _ = tx_err.send((
                            0,
                            WireMsg::SecEvent(SecJobEvent {
                                ts_ms: now_ms(),
                                tool: lbl.clone(),
                                line: format!("[err] {line}"),
                                done: false,
                            }),
                        ));
                    }
                }
            })
        });

        let wait_res = tokio::time::timeout(Duration::from_secs(SEC_JOB_TIMEOUT_SECS), async {
            let status = child.wait().await;
            if let Some(h) = out_handle {
                let _ = h.await;
            }
            if let Some(h) = err_handle {
                let _ = h.await;
            }
            status
        })
        .await;

        let msg = match wait_res {
            Ok(Ok(s)) => format!("<<< {bin} finalizado (codigo {:?})", s.code()),
            Ok(Err(e)) => format!("<<< Error esperando {bin}: {e}"),
            Err(_) => {
                let _ = child.kill().await;
                format!("<<< {bin} detenido por timeout ({SEC_JOB_TIMEOUT_SECS}s)")
            }
        };
        let _ = tx.send((
            0,
            WireMsg::SecEvent(SecJobEvent {
                ts_ms: now_ms(),
                tool: label.to_string(),
                line: msg,
                done: true,
            }),
        ));
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_and_url_helpers_work() {
        assert_eq!(extract_host("http://127.0.0.1:3003/robots.txt"), "127.0.0.1");
        assert_eq!(extract_host("https://example.org/test"), "example.org");
        assert_eq!(extract_host("127.0.0.1"), "127.0.0.1");

        assert_eq!(normalize_http_url("127.0.0.1", 3003), "http://127.0.0.1:3003");
        assert_eq!(normalize_http_url("127.0.0.1:3001", 3003), "http://127.0.0.1:3001");
        assert_eq!(
            normalize_http_url("http://127.0.0.1:3002/", 3003),
            "http://127.0.0.1:3002"
        );
    }

    #[test]
    fn sanitize_target_and_extra_reject_injections() {
        assert!(sanitize_target("http://127.0.0.1:3003").is_some());
        assert!(sanitize_target("127.0.0.1; rm -rf /").is_none());
        assert!(sanitize_target("$(whoami)").is_none());

        assert_eq!(
            sanitize_extra(SecTool::NmapFast, "3001,3002,3003-3099"),
            Some("3001,3002,3003-3099".to_string())
        );
        assert!(sanitize_extra(SecTool::NmapFast, "80 -oN /tmp/pwn").is_none());

        assert_eq!(
            sanitize_extra(SecTool::Ffuf, "/home/poco/wordlists/web-common.txt"),
            Some("/home/poco/wordlists/web-common.txt".to_string())
        );
        assert!(sanitize_extra(SecTool::Ffuf, "/home/poco/wordlists/../.ssh/id_ed25519").is_none());
        assert!(sanitize_extra(SecTool::Gobuster, "/etc/passwd").is_none());
        assert!(sanitize_extra(SecTool::Nikto, "anything").is_none());
    }
}
