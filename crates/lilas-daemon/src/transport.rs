use lilas_proto::obd::{
    dtc_description, parse_dtcs, parse_ect, parse_fuel_trim, parse_maf, parse_readiness, parse_rpm,
    parse_speed, parse_throttle, parse_voltage,
};
use lilas_proto::{DtcEntry, MotoSnapshot, ObdSnapshot, ReadinessStatus};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

#[derive(Debug, Clone)]
pub enum SampleData {
    Obd(ObdSnapshot),
    Moto(MotoSnapshot),
}

pub enum TransportBackend {
    Sim(SimTransport),
    TcpElm(TcpBridgeTransport),
}

impl TransportBackend {
    pub fn from_spec(spec: &str) -> Self {
        if let Some(addr) = spec.strip_prefix("tcp://") {
            Self::TcpElm(TcpBridgeTransport::new(addr.to_string()))
        } else {
            let profile = spec.strip_prefix("sim:").unwrap_or(spec);
            Self::Sim(SimTransport::new(profile))
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::Sim(s) => format!("sim:{}", s.profile),
            Self::TcpElm(t) => format!("tcp://{}", t.addr),
        }
    }

    pub fn switch_profile(&mut self, profile: &str) {
        *self = Self::from_spec(profile);
    }

    pub async fn sample(&mut self, read_dtcs: bool) -> SampleData {
        match self {
            Self::Sim(s) => s.next_sample(),
            Self::TcpElm(t) => SampleData::Obd(t.poll(read_dtcs).await),
        }
    }

    pub async fn clear_dtcs(&mut self) -> String {
        match self {
            Self::Sim(s) => {
                s.cleared = true;
                "Simulador: DTCs borrados".to_string()
            }
            Self::TcpElm(t) => t.send_clear().await,
        }
    }
}

pub struct SimTransport {
    pub profile: String,
    tick: u64,
    pub cleared: bool,
}

impl SimTransport {
    pub fn new(profile: &str) -> Self {
        let valid = match profile {
            "jetta-ok" | "jetta-vacuo" | "infiniti-tcm" | "blast125" => profile,
            _ => "jetta-ok",
        };
        Self {
            profile: valid.to_string(),
            tick: 0,
            cleared: false,
        }
    }

    pub fn next_sample(&mut self) -> SampleData {
        self.tick = self.tick.wrapping_add(1);
        let phase = (self.tick as f32) * 0.25;
        let wave = phase.sin();

        if self.profile == "blast125" {
            let rpm = (2800.0 + wave * 2400.0 + ((self.tick % 40) as f32) * 55.0).clamp(1350.0, 8900.0) as u16;
            let spd = ((rpm as f32 - 1350.0) / 85.0).clamp(0.0, 98.0) as u8;
            return SampleData::Moto(MotoSnapshot {
                rpm,
                speed_kmh: spd,
                voltage_v: 13.7 + wave * 0.25,
                head_temp_c: 132 + (wave * 14.0) as i16,
                neutral: spd == 0,
                left_signal: (self.tick / 6).is_multiple_of(4),
                right_signal: false,
                high_beam: (self.tick / 20) % 2 == 1,
            });
        }

        match self.profile.as_str() {
            "jetta-vacuo" => {
                let dtcs = if self.cleared {
                    Vec::new()
                } else {
                    vec![DtcEntry {
                        code: "P0171".into(),
                        pending: true,
                        description: dtc_description("P0171").into(),
                    }]
                };
                SampleData::Obd(ObdSnapshot {
                    rpm: 810.0 + wave * 65.0,
                    speed_kmh: 0,
                    ect_c: 89 + (wave * 2.0) as i16,
                    stft_pct: 7.4 + wave * 2.1,
                    ltft_pct: 14.8,
                    throttle_pct: 12.5 + wave * 1.2,
                    maf_gps: 2.9 + wave * 0.25,
                    voltage_v: 13.9 + wave * 0.1,
                    readiness: ReadinessStatus {
                        mil_on: false,
                        dtc_count: 0,
                        monitors_ready: 5,
                        monitors_total: 8,
                    },
                    dtcs,
                })
            }
            "infiniti-tcm" => {
                let dtcs = if self.cleared {
                    Vec::new()
                } else {
                    vec![
                        DtcEntry {
                            code: "P0720".into(),
                            pending: false,
                            description: dtc_description("P0720").into(),
                        },
                        DtcEntry {
                            code: "P0500".into(),
                            pending: false,
                            description: dtc_description("P0500").into(),
                        },
                    ]
                };
                SampleData::Obd(ObdSnapshot {
                    rpm: 1650.0 + wave * 850.0,
                    speed_kmh: 0, // Falla clasica VSS/TCM: RPM suben con velocidad en 0
                    ect_c: 92 + (wave * 2.0) as i16,
                    stft_pct: 0.8 + wave * 1.1,
                    ltft_pct: -1.6,
                    throttle_pct: 22.0 + wave * 10.0,
                    maf_gps: 8.4 + wave * 3.0,
                    voltage_v: 14.1 + wave * 0.1,
                    readiness: ReadinessStatus {
                        mil_on: !self.cleared,
                        dtc_count: dtcs.len() as u8,
                        monitors_ready: 7,
                        monitors_total: 8,
                    },
                    dtcs,
                })
            }
            _ => {
                // jetta-ok
                let rpm = 830.0 + (wave.abs() * 1400.0);
                let spd = if rpm > 1200.0 { ((rpm - 1100.0) / 22.0) as u8 } else { 0 };
                SampleData::Obd(ObdSnapshot {
                    rpm,
                    speed_kmh: spd,
                    ect_c: 90 + (wave * 1.5) as i16,
                    stft_pct: 0.5 + wave * 1.8,
                    ltft_pct: 1.6,
                    throttle_pct: 14.0 + wave.abs() * 18.0,
                    maf_gps: 3.3 + wave.abs() * 6.0,
                    voltage_v: 14.0 + wave * 0.1,
                    readiness: ReadinessStatus {
                        mil_on: false,
                        dtc_count: 0,
                        monitors_ready: 8,
                        monitors_total: 8,
                    },
                    dtcs: Vec::new(),
                })
            }
        }
    }
}

pub struct TcpBridgeTransport {
    pub addr: String,
    stream: Option<TcpStream>,
    initialized: bool,
    last: ObdSnapshot,
}

impl TcpBridgeTransport {
    pub fn new(addr: String) -> Self {
        Self {
            addr,
            stream: None,
            initialized: false,
            last: ObdSnapshot {
                rpm: 0.0,
                speed_kmh: 0,
                ect_c: 0,
                stft_pct: 0.0,
                ltft_pct: 0.0,
                throttle_pct: 0.0,
                maf_gps: 0.0,
                voltage_v: 0.0,
                readiness: ReadinessStatus {
                    mil_on: false,
                    dtc_count: 0,
                    monitors_ready: 0,
                    monitors_total: 8,
                },
                dtcs: Vec::new(),
            },
        }
    }

    async fn ensure_connected(&mut self) -> Result<(), String> {
        if self.stream.is_some() {
            return Ok(());
        }
        let s = tokio::time::timeout(Duration::from_secs(2), TcpStream::connect(&self.addr))
            .await
            .map_err(|_| "Timeout TCP ELM327".to_string())?
            .map_err(|e| format!("Error TCP ELM327: {e}"))?;
        self.stream = Some(s);
        self.initialized = false;
        for cmd in ["ATZ", "ATE0", "ATL0", "ATS1", "ATSP0"] {
            let _ = self.exchange(cmd).await;
        }
        self.initialized = true;
        Ok(())
    }

    async fn exchange(&mut self, cmd: &str) -> Result<String, String> {
        let Some(stream) = self.stream.as_mut() else {
            return Err("No conectado".into());
        };
        let payload = format!("{cmd}\r");
        if let Err(e) = stream.write_all(payload.as_bytes()).await {
            self.stream = None;
            return Err(format!("Write error: {e}"));
        }
        let mut buf = Vec::with_capacity(256);
        let mut chunk = [0u8; 128];
        let deadline = tokio::time::Instant::now() + Duration::from_millis(900);
        while tokio::time::Instant::now() < deadline {
            match tokio::time::timeout(Duration::from_millis(200), stream.read(&mut chunk)).await {
                Ok(Ok(0)) => {
                    self.stream = None;
                    break;
                }
                Ok(Ok(n)) => {
                    buf.extend_from_slice(&chunk[..n]);
                    if buf.contains(&b'>') {
                        break;
                    }
                }
                Ok(Err(_)) => {
                    self.stream = None;
                    break;
                }
                Err(_) => break,
            }
        }
        Ok(String::from_utf8_lossy(&buf).to_string())
    }

    pub async fn poll(&mut self, read_dtcs: bool) -> ObdSnapshot {
        if self.ensure_connected().await.is_err() {
            return self.last.clone();
        }
        if let Ok(r) = self.exchange("010C").await {
            if let Some(v) = parse_rpm(&r) {
                self.last.rpm = v;
            }
        }
        if let Ok(r) = self.exchange("010D").await {
            if let Some(v) = parse_speed(&r) {
                self.last.speed_kmh = v;
            }
        }
        if let Ok(r) = self.exchange("0105").await {
            if let Some(v) = parse_ect(&r) {
                self.last.ect_c = v;
            }
        }
        if let Ok(r) = self.exchange("0106").await {
            if let Some(v) = parse_fuel_trim(&r, 0x06) {
                self.last.stft_pct = v;
            }
        }
        if let Ok(r) = self.exchange("0107").await {
            if let Some(v) = parse_fuel_trim(&r, 0x07) {
                self.last.ltft_pct = v;
            }
        }
        if let Ok(r) = self.exchange("0111").await {
            if let Some(v) = parse_throttle(&r) {
                self.last.throttle_pct = v;
            }
        }
        if let Ok(r) = self.exchange("0110").await {
            if let Some(v) = parse_maf(&r) {
                self.last.maf_gps = v;
            }
        }
        if let Ok(r) = self.exchange("ATRV").await {
            if let Some(v) = parse_voltage(&r) {
                self.last.voltage_v = v;
            }
        }
        if read_dtcs {
            if let Ok(r) = self.exchange("0101").await {
                if let Some(st) = parse_readiness(&r) {
                    self.last.readiness = st;
                }
            }
            let mut dtcs = Vec::new();
            if let Ok(r) = self.exchange("03").await {
                dtcs.extend(parse_dtcs(&r, false));
            }
            if let Ok(r) = self.exchange("07").await {
                dtcs.extend(parse_dtcs(&r, true));
            }
            self.last.dtcs = dtcs;
        }
        self.last.clone()
    }

    pub async fn send_clear(&mut self) -> String {
        if self.ensure_connected().await.is_err() {
            return "ELM327 TCP no conectado".into();
        }
        match self.exchange("04").await {
            Ok(_) => {
                self.last.dtcs.clear();
                "Comando 04 (borrar DTCs) enviado".into()
            }
            Err(e) => format!("Error borrando DTCs: {e}"),
        }
    }
}
