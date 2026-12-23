use lilas_proto::BridgeCmd;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

fn yt_cookies_arg() -> Option<String> {
    let home = std::env::var("HOME").ok()?;
    let path = PathBuf::from(home).join(".config/lilas/yt-cookies.txt");
    path.is_file()
        .then(|| format!("--ytdl-raw-options=cookies={}", path.display()))
}

fn reap_in_background(mut child: Child) {
    std::thread::spawn(move || {
        let _ = child.wait();
    });
}

pub fn execute_bridge_cmd(cmd: &BridgeCmd) -> String {
    match cmd {
        BridgeCmd::PlayVideo { url } => {
            let mut c = Command::new("mpv");
            if let Some(arg) = yt_cookies_arg() {
                c.arg(arg);
            }
            match c
                .arg(url)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                Ok(child) => {
                    reap_in_background(child);
                    format!("OK mpv video lanzado: {url}")
                }
                Err(e) => format!("ERR mpv: {e}"),
            }
        }
        BridgeCmd::PlayAudio { url } => {
            let mut c = Command::new("mpv");
            c.arg("--no-video");
            if let Some(arg) = yt_cookies_arg() {
                c.arg(arg);
            }
            match c
                .arg(url)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                Ok(child) => {
                    reap_in_background(child);
                    format!("OK mpv audio lanzado: {url}")
                }
                Err(e) => format!("ERR mpv audio: {e}"),
            }
        }
        BridgeCmd::OpenPdf { path } => match Command::new("zathura")
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => {
                reap_in_background(child);
                format!("OK zathura abierto: {path}")
            }
            Err(e) => format!("ERR zathura: {e}"),
        },
        BridgeCmd::Clipboard { text } => match Command::new("xclip")
            .args(["-selection", "clipboard"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(mut child) => {
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(text.as_bytes());
                }
                reap_in_background(child);
                let preview: String = text.chars().take(40).collect();
                format!("OK portapapeles actualizado ({} chars): {preview}", text.len())
            }
            Err(e) => format!("ERR xclip: {e}"),
        },
    }
}

pub fn read_local_clipboard() -> Result<String, String> {
    let out = Command::new("xclip")
        .args(["-selection", "clipboard", "-o"])
        .output()
        .map_err(|e| format!("Error ejecutando xclip: {e}"))?;
    if !out.status.success() {
        return Err("Portapapeles vacio o sin X11".into());
    }
    let txt = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if txt.is_empty() {
        Err("Portapapeles vacio".into())
    } else {
        Ok(txt)
    }
}
