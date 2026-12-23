use lilas_proto::TelemetryFrame;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub struct SessionRecorder {
    dir: PathBuf,
    active_file: Option<PathBuf>,
    last_file: Option<PathBuf>,
}

impl SessionRecorder {
    pub fn new(dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&dir);
        Self {
            dir,
            active_file: None,
            last_file: None,
        }
    }

    pub fn is_recording(&self) -> bool {
        self.active_file.is_some()
    }

    pub fn toggle(&mut self) -> String {
        if let Some(path) = self.active_file.take() {
            self.last_file = Some(path.clone());
            format!("Grabacion detenida: {}", path.display())
        } else {
            let secs = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let path = self.dir.join(format!("session_{secs}.jsonl"));
            self.active_file = Some(path.clone());
            self.last_file = Some(path.clone());
            format!("Grabando sesion en: {}", path.display())
        }
    }

    pub fn record_frame(&self, frame: &TelemetryFrame) {
        let Some(ref path) = self.active_file else {
            return;
        };
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
            if let Ok(line) = serde_json::to_string(frame) {
                let _ = writeln!(f, "{line}");
            }
        }
    }

    pub fn export_last_markdown(&self) -> Result<PathBuf, String> {
        let src = self
            .active_file
            .as_ref()
            .or(self.last_file.as_ref())
            .ok_or_else(|| "No hay sesion grabada todavia (presiona 'r' para grabar)".to_string())?;
        export_jsonl_to_markdown(src)
    }
}

pub fn export_jsonl_to_markdown(jsonl_path: &Path) -> Result<PathBuf, String> {
    let file = File::open(jsonl_path).map_err(|e| format!("Error abriendo {}: {e}", jsonl_path.display()))?;
    let reader = BufReader::new(file);
    let mut frames: Vec<TelemetryFrame> = Vec::new();
    for line in reader.lines().map_while(Result::ok) {
        if let Ok(f) = serde_json::from_str::<TelemetryFrame>(&line) {
            frames.push(f);
        }
    }
    if frames.is_empty() {
        return Err("La sesion no contiene tramas validas".to_string());
    }

    let md_path = jsonl_path.with_extension("md");
    let mut out = String::new();
    let first = &frames[0];
    let last = &frames[frames.len() - 1];
    out.push_str("# Reporte de Telemetria `lilas-deck`\n\n");
    out.push_str(&format!("- **Fuente:** `{}`\n", last.source));
    out.push_str(&format!("- **Nodo:** `{}`\n", last.node.hostname));
    out.push_str(&format!("- **Tramas registradas:** `{}`\n", frames.len()));
    out.push_str(&format!("- **Rango ts (ms):** `{}` -> `{}`\n\n", first.ts_ms, last.ts_ms));

    let obd_samples: Vec<_> = frames.iter().filter_map(|f| f.obd.as_ref()).collect();
    if !obd_samples.is_empty() {
        let max_rpm = obd_samples.iter().map(|o| o.rpm).fold(0.0f32, f32::max);
        let max_spd = obd_samples.iter().map(|o| o.speed_kmh).max().unwrap_or(0);
        let max_ect = obd_samples.iter().map(|o| o.ect_c).max().unwrap_or(0);
        let min_v = obd_samples.iter().map(|o| o.voltage_v).fold(99.0f32, f32::min);
        let avg_ltft = obd_samples.iter().map(|o| o.ltft_pct).sum::<f32>() / obd_samples.len() as f32;

        out.push_str("## Resumen OBD-II\n");
        out.push_str("| Metrica | Valor |\n| :--- | :---: |\n");
        out.push_str(&format!("| RPM maximas | `{max_rpm:.0}` |\n"));
        out.push_str(&format!("| Velocidad maxima | `{max_spd} km/h` |\n"));
        out.push_str(&format!("| ECT maxima | `{max_ect} °C` |\n"));
        out.push_str(&format!("| Voltaje minimo | `{min_v:.2} V` |\n"));
        out.push_str(&format!("| LTFT promedio | `{avg_ltft:+.2}%` |\n\n"));

        if let Some(last_obd) = obd_samples.last() {
            out.push_str("## Codigos DTC detectados\n");
            if last_obd.dtcs.is_empty() {
                out.push_str("- Sin codigos DTC activos ni pendientes.\n\n");
            } else {
                for dtc in &last_obd.dtcs {
                    let kind = if dtc.pending { "Pendiente" } else { "Activo" };
                    out.push_str(&format!("- **`{}`** ({kind}): {}\n", dtc.code, dtc.description));
                }
                out.push('\n');
            }
        }
    }

    if !last.checklist.is_empty() {
        out.push_str("## Checklist automatico\n");
        for item in &last.checklist {
            out.push_str(&format!("- **{:?}** — {}: {}\n", item.status, item.label, item.detail));
        }
        out.push('\n');
    }

    fs::write(&md_path, out).map_err(|e| format!("Error escribiendo {}: {e}", md_path.display()))?;
    Ok(md_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lilas_proto::{NodeHealth, ObdSnapshot, ReadinessStatus};

    #[test]
    fn exports_jsonl_session_to_markdown() {
        let tmp = std::env::temp_dir().join("lilas_test_rec");
        let _ = fs::create_dir_all(&tmp);
        let jsonl = tmp.join("sample.jsonl");
        let frame = TelemetryFrame {
            ts_ms: 1700000000000,
            source: "sim:jetta-vacuo".to_string(),
            recording: true,
            obd: Some(ObdSnapshot {
                rpm: 840.0,
                speed_kmh: 0,
                ect_c: 90,
                stft_pct: 5.5,
                ltft_pct: 14.8,
                throttle_pct: 11.0,
                maf_gps: 3.0,
                voltage_v: 13.8,
                readiness: ReadinessStatus {
                    mil_on: false,
                    dtc_count: 0,
                    monitors_ready: 5,
                    monitors_total: 8,
                },
                dtcs: vec![],
            }),
            moto: None,
            node: NodeHealth {
                hostname: "lena".to_string(),
                load_1m: 0.4,
                mem_used_mb: 1200,
                mem_total_mb: 5200,
                battery_pct: Some(80),
                temp_c: Some(36.5),
                link_hint: "LAN".to_string(),
            },
            checklist: vec![],
            alerts: vec![],
        };
        let line = serde_json::to_string(&frame).unwrap();
        fs::write(&jsonl, format!("{line}\n")).unwrap();
        let md = export_jsonl_to_markdown(&jsonl).expect("export md");
        let content = fs::read_to_string(&md).unwrap();
        assert!(content.contains("sim:jetta-vacuo"));
        assert!(content.contains("840"));
        let _ = fs::remove_dir_all(&tmp);
    }
}
