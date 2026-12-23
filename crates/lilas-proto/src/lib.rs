pub mod obd;
pub mod theme;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WireMsg {
    Auth { token: String },
    Ack { ok: bool, message: String },
    Telemetry(TelemetryFrame),
    Control(ControlCmd),
    SecStart(SecJobSpec),
    SecStop,
    SecEvent(SecJobEvent),
    Bridge(BridgeCmd),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ControlCmd {
    ReadDtc,
    ClearDtc,
    ToggleRecord,
    ExportMarkdown,
    SwitchProfile { profile: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SecJobSpec {
    pub tool: SecTool,
    pub target: String,
    pub extra: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SecTool {
    NmapFast,
    Gobuster,
    Ffuf,
    Nikto,
    HttpHeaders,
    DigDns,
    Whois,
    BinwalkInfo,
    BinaryInspect,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SecJobEvent {
    pub ts_ms: u64,
    pub tool: String,
    pub line: String,
    pub done: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BridgeCmd {
    PlayVideo { url: String },
    PlayAudio { url: String },
    OpenPdf { path: String },
    Clipboard { text: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TelemetryFrame {
    pub ts_ms: u64,
    pub source: String,
    pub recording: bool,
    pub obd: Option<ObdSnapshot>,
    pub moto: Option<MotoSnapshot>,
    pub node: NodeHealth,
    pub checklist: Vec<CheckItem>,
    pub alerts: Vec<Alert>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ObdSnapshot {
    pub rpm: f32,
    pub speed_kmh: u8,
    pub ect_c: i16,
    pub stft_pct: f32,
    pub ltft_pct: f32,
    pub throttle_pct: f32,
    pub maf_gps: f32,
    pub voltage_v: f32,
    pub readiness: ReadinessStatus,
    pub dtcs: Vec<DtcEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ReadinessStatus {
    pub mil_on: bool,
    pub dtc_count: u8,
    pub monitors_ready: u8,
    pub monitors_total: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DtcEntry {
    pub code: String,
    pub pending: bool,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MotoSnapshot {
    pub rpm: u16,
    pub speed_kmh: u8,
    pub voltage_v: f32,
    pub head_temp_c: i16,
    pub neutral: bool,
    pub left_signal: bool,
    pub right_signal: bool,
    pub high_beam: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NodeHealth {
    pub hostname: String,
    pub load_1m: f32,
    pub mem_used_mb: u32,
    pub mem_total_mb: u32,
    pub battery_pct: Option<u8>,
    pub temp_c: Option<f32>,
    pub link_hint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CheckItem {
    pub label: String,
    pub status: CheckStatus,
    pub detail: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Ok,
    Warn,
    Fail,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Alert {
    pub level: CheckStatus,
    pub message: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_msg_roundtrip_json() {
        let msg = WireMsg::Auth {
            token: "deadbeef".to_string(),
        };
        let encoded = serde_json::to_string(&msg).expect("serialize");
        let decoded: WireMsg = serde_json::from_str(&encoded).expect("deserialize");
        assert_eq!(msg, decoded);

        let ctl = WireMsg::Control(ControlCmd::SwitchProfile {
            profile: "infiniti-tcm".to_string(),
        });
        let s = serde_json::to_string(&ctl).expect("serialize");
        let d: WireMsg = serde_json::from_str(&s).expect("deserialize");
        assert_eq!(ctl, d);

        let sec = WireMsg::SecStart(SecJobSpec {
            tool: SecTool::Ffuf,
            target: "http://127.0.0.1:3003".to_string(),
            extra: None,
        });
        let ss = serde_json::to_string(&sec).expect("serialize sec");
        let sd: WireMsg = serde_json::from_str(&ss).expect("deserialize sec");
        assert_eq!(sec, sd);

        let br = WireMsg::Bridge(BridgeCmd::Clipboard {
            text: "hola lena".to_string(),
        });
        let bs = serde_json::to_string(&br).expect("serialize bridge");
        let bd: WireMsg = serde_json::from_str(&bs).expect("deserialize bridge");
        assert_eq!(br, bd);

        let st = WireMsg::SecStop;
        let sts = serde_json::to_string(&st).expect("serialize sec_stop");
        let std: WireMsg = serde_json::from_str(&sts).expect("deserialize sec_stop");
        assert_eq!(st, std);
    }
}
