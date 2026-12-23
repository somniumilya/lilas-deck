use crate::{Alert, CheckItem, CheckStatus, DtcEntry, ObdSnapshot, ReadinessStatus};

/// Extrae bytes hexadecimales limpios de una respuesta ELM327 ignorando eco,
/// espacios, saltos de linea, prompt '>' y mensajes de estado.
pub fn extract_hex_bytes(raw: &str) -> Vec<u8> {
    let upper = raw.to_ascii_uppercase();
    if upper.contains("NO DATA")
        || upper.contains("UNABLE TO CONNECT")
        || upper.contains("ERROR")
        || upper.contains("?")
    {
        return Vec::new();
    }

    let mut bytes = Vec::new();
    for line in upper.lines() {
        let trimmed = line.trim().trim_end_matches('>').trim();
        if trimmed.is_empty()
            || trimmed.starts_with("SEARCHING")
            || trimmed.starts_with("BUS INIT")
            || trimmed.starts_with("AT")
        {
            continue;
        }
        // Si trae encabezado tipo "0:" o "1:" en tramas multilinea ISO-TP, omitimos el prefijo.
        let cleaned = if let Some((_, rest)) = trimmed.split_once(':') {
            rest.trim()
        } else {
            trimmed
        };
        for tok in cleaned.split_whitespace() {
            if tok.len() == 2 {
                if let Ok(b) = u8::from_str_radix(tok, 16) {
                    bytes.push(b);
                }
            } else if tok.len() >= 4 && tok.len() % 2 == 0 && tok.chars().all(|c| c.is_ascii_hexdigit()) {
                for chunk in tok.as_bytes().chunks(2) {
                    if let Ok(s) = std::str::from_utf8(chunk) {
                        if let Ok(b) = u8::from_str_radix(s, 16) {
                            bytes.push(b);
                        }
                    }
                }
            }
        }
    }
    bytes
}

fn find_pid_payload(raw: &str, mode_resp: u8, pid: u8, needed: usize) -> Option<Vec<u8>> {
    let bytes = extract_hex_bytes(raw);
    for i in 0..bytes.len() {
        if bytes[i] == mode_resp && i + 1 + needed < bytes.len() && bytes[i + 1] == pid {
            return Some(bytes[i + 2..i + 2 + needed].to_vec());
        }
    }
    None
}

/// PID 010C -> RPM = ((A * 256) + B) / 4.0
pub fn parse_rpm(raw: &str) -> Option<f32> {
    let p = find_pid_payload(raw, 0x41, 0x0C, 2)?;
    Some(((p[0] as u16) * 256 + (p[1] as u16)) as f32 / 4.0)
}

/// PID 010D -> Velocidad km/h = A
pub fn parse_speed(raw: &str) -> Option<u8> {
    let p = find_pid_payload(raw, 0x41, 0x0D, 1)?;
    Some(p[0])
}

/// PID 0105 -> Temperatura refrigerante ECT (°C) = A - 40
pub fn parse_ect(raw: &str) -> Option<i16> {
    let p = find_pid_payload(raw, 0x41, 0x05, 1)?;
    Some(p[0] as i16 - 40)
}

/// PID 0106 (STFT) / 0107 (LTFT) -> % = (A - 128) * 100 / 128
pub fn parse_fuel_trim(raw: &str, pid: u8) -> Option<f32> {
    let p = find_pid_payload(raw, 0x41, pid, 1)?;
    Some(((p[0] as f32) - 128.0) * 100.0 / 128.0)
}

/// PID 0111 -> Posicion de mariposa (%) = A * 100 / 255
pub fn parse_throttle(raw: &str) -> Option<f32> {
    let p = find_pid_payload(raw, 0x41, 0x11, 1)?;
    Some((p[0] as f32) * 100.0 / 255.0)
}

/// PID 0110 -> Flujo MAF (g/s) = ((A * 256) + B) / 100.0
pub fn parse_maf(raw: &str) -> Option<f32> {
    let p = find_pid_payload(raw, 0x41, 0x10, 2)?;
    Some(((p[0] as u16) * 256 + (p[1] as u16)) as f32 / 100.0)
}

/// ATRV -> Voltaje de bateria (ej: "14.1V" o "12.6 V")
pub fn parse_voltage(raw: &str) -> Option<f32> {
    for tok in raw.split_whitespace() {
        let cleaned = tok.trim_end_matches(|c: char| !c.is_ascii_digit() && c != '.');
        if cleaned.contains('.') {
            if let Ok(v) = cleaned.parse::<f32>() {
                if (5.0..=24.0).contains(&v) {
                    return Some(v);
                }
            }
        }
    }
    None
}

/// PID 0101 -> MIL + numero de DTCs + monitores I/M Readiness
pub fn parse_readiness(raw: &str) -> Option<ReadinessStatus> {
    let p = find_pid_payload(raw, 0x41, 0x01, 4)?;
    let mil_on = (p[0] & 0x80) != 0;
    let dtc_count = p[0] & 0x7F;
    // Byte B: bits 0..2 disponibles (misfire, fuel, comp), bits 4..6 incompletos
    // Byte C: disponibles continuos/no-continuos, Byte D: incompletos (1 = incompleto)
    let mut total: u8 = 0;
    let mut ready: u8 = 0;
    for bit in 0..3u8 {
        if (p[1] & (1 << bit)) != 0 {
            total += 1;
            if (p[1] & (1 << (bit + 4))) == 0 {
                ready += 1;
            }
        }
    }
    for bit in 0..8u8 {
        if (p[2] & (1 << bit)) != 0 {
            total += 1;
            if (p[3] & (1 << bit)) == 0 {
                ready += 1;
            }
        }
    }
    Some(ReadinessStatus {
        mil_on,
        dtc_count,
        monitors_ready: ready,
        monitors_total: total.max(1),
    })
}

/// Decodifica DTCs de respuesta Modo 03 (0x43, activos) o Modo 07 (0x47, pendientes).
pub fn parse_dtcs(raw: &str, pending: bool) -> Vec<DtcEntry> {
    let mode_resp = if pending { 0x47 } else { 0x43 };
    let bytes = extract_hex_bytes(raw);
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == mode_resp {
            i += 1;
            while i + 1 < bytes.len() {
                // Si aparece otra cabecera de respuesta del mismo modo, avanzamos
                if bytes[i] == mode_resp {
                    break;
                }
                let b1 = bytes[i];
                let b2 = bytes[i + 1];
                i += 2;
                if b1 == 0 && b2 == 0 {
                    continue;
                }
                let code = decode_dtc_pair(b1, b2);
                if !out.iter().any(|d: &DtcEntry| d.code == code && d.pending == pending) {
                    out.push(DtcEntry {
                        description: dtc_description(&code).to_string(),
                        code,
                        pending,
                    });
                }
            }
        } else {
            i += 1;
        }
    }
    out
}

pub fn decode_dtc_pair(b1: u8, b2: u8) -> String {
    let prefix = match (b1 >> 6) & 0x03 {
        0 => 'P',
        1 => 'C',
        2 => 'B',
        _ => 'U',
    };
    let d1 = (b1 >> 4) & 0x03;
    let d2 = b1 & 0x0F;
    let d3 = (b2 >> 4) & 0x0F;
    let d4 = b2 & 0x0F;
    format!("{prefix}{d1:X}{d2:X}{d3:X}{d4:X}")
}

/// Diccionario en espanol orientado a VW Jetta Mk4 (ME7.5) e Infiniti Q50/Q60 + genericos OBD-II.
pub fn dtc_description(code: &str) -> &'static str {
    match code {
        "P0171" => "Mezcla pobre Banco 1 (fuga de vacio, MAF sucio o presion combustible)",
        "P0172" => "Mezcla rica Banco 1 (inyector goteando, MAF o sensor O2)",
        "P0118" => "Sensor temperatura refrigerante (ECT / G62) señal alta",
        "P0102" => "Sensor flujo de aire (MAF) entrada baja",
        "P0300" => "Fallo de encendido multiple / aleatorio detectado",
        "P0301" => "Fallo de encendido en cilindro 1",
        "P0420" => "Eficiencia de catalizador por debajo del umbral (Banco 1)",
        "P0500" => "Fallo en sensor de velocidad del vehiculo (VSS)",
        "P0720" => "Circuito sensor velocidad eje de salida transmision (TCM / RE7R01A)",
        "C1138" => "Fallo sincronizacion / calibracion direccion activa ABS/DAST",
        "B2631" => "Sensor de carga solar (frecuente falso positivo en sombra)",
        "U1000" => "Fallo de comunicacion en bus CAN",
        _ => "Codigo OBD-II generico / fabricante (consultar manual de servicio)",
    }
}

/// Evalua automaticamente el checklist pre-compra VW Jetta 2004 (Mk4 K-Line) y alertas.
pub fn evaluate_jetta_checklist(obd: &ObdSnapshot) -> (Vec<CheckItem>, Vec<Alert>) {
    let mut items = Vec::new();
    let mut alerts = Vec::new();

    // 1. Monitores I/M Readiness
    let ready_status = if obd.readiness.monitors_ready >= obd.readiness.monitors_total {
        CheckStatus::Ok
    } else if obd.readiness.monitors_ready + 1 >= obd.readiness.monitors_total {
        CheckStatus::Warn
    } else {
        alerts.push(Alert {
            level: CheckStatus::Fail,
            message: format!(
                "I/M Readiness incompleto ({}/{}) — posible borrado reciente de fallas",
                obd.readiness.monitors_ready, obd.readiness.monitors_total
            ),
        });
        CheckStatus::Fail
    };
    items.push(CheckItem {
        label: "I/M Readiness".to_string(),
        status: ready_status,
        detail: format!(
            "{}/{} listos",
            obd.readiness.monitors_ready, obd.readiness.monitors_total
        ),
    });

    // 2. LTFT (+/-10%)
    let ltft_abs = obd.ltft_pct.abs();
    let ltft_status = if ltft_abs <= 7.0 {
        CheckStatus::Ok
    } else if ltft_abs <= 10.0 {
        CheckStatus::Warn
    } else {
        alerts.push(Alert {
            level: CheckStatus::Fail,
            message: format!(
                "LTFT {:+.1}% fuera de rango (±10%) — revisar vacio / MAF / O2",
                obd.ltft_pct
            ),
        });
        CheckStatus::Fail
    };
    items.push(CheckItem {
        label: "LTFT / STFT".to_string(),
        status: ltft_status,
        detail: format!("{:+.1}% / {:+.1}%", obd.ltft_pct, obd.stft_pct),
    });

    // 3. Temperatura refrigerante ECT (~90 C)
    let ect_status = if (82..=99).contains(&obd.ect_c) {
        CheckStatus::Ok
    } else if obd.ect_c < 82 {
        CheckStatus::Warn
    } else {
        alerts.push(Alert {
            level: CheckStatus::Fail,
            message: format!("ECT alto ({} °C) — revisar ventiladores / termostato", obd.ect_c),
        });
        CheckStatus::Fail
    };
    items.push(CheckItem {
        label: "ECT (G62)".to_string(),
        status: ect_status,
        detail: format!("{} °C", obd.ect_c),
    });

    // 4. Voltaje bateria / alternador
    let v_status = if (13.2..=14.7).contains(&obd.voltage_v) {
        CheckStatus::Ok
    } else if (12.2..13.2).contains(&obd.voltage_v) {
        CheckStatus::Warn
    } else {
        alerts.push(Alert {
            level: CheckStatus::Fail,
            message: format!("Voltaje anomalo ({:.1} V) — revisar bateria/alternador", obd.voltage_v),
        });
        CheckStatus::Fail
    };
    items.push(CheckItem {
        label: "Voltaje".to_string(),
        status: v_status,
        detail: format!("{:.1} V", obd.voltage_v),
    });

    // 5. DTCs activos / pendientes
    let dtc_status = if obd.dtcs.is_empty() && !obd.readiness.mil_on {
        CheckStatus::Ok
    } else if obd.dtcs.iter().all(|d| d.pending) {
        alerts.push(Alert {
            level: CheckStatus::Warn,
            message: format!("{} codigo(s) pendiente(s) detectado(s)", obd.dtcs.len()),
        });
        CheckStatus::Warn
    } else {
        alerts.push(Alert {
            level: CheckStatus::Fail,
            message: format!("{} DTC(s) activo(s) / MIL={}", obd.dtcs.len(), obd.readiness.mil_on),
        });
        CheckStatus::Fail
    };
    items.push(CheckItem {
        label: "DTCs / MIL".to_string(),
        status: dtc_status,
        detail: format!("{} codigos", obd.dtcs.len()),
    });

    (items, alerts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_elm327_pids() {
        assert_eq!(parse_rpm("41 0C 0B B8\r\n>"), Some(750.0));
        assert_eq!(parse_speed("41 0D 3C >"), Some(60));
        assert_eq!(parse_ect("41 05 82"), Some(90));
        let ltft = parse_fuel_trim("41 07 93", 0x07).expect("ltft");
        assert!((ltft - 14.84375).abs() < 0.01);
        assert_eq!(parse_voltage("14.1V\r\n>"), Some(14.1));
        assert_eq!(parse_maf("41 10 01 90"), Some(4.0));
    }

    #[test]
    fn handles_no_data_and_multiline_frames() {
        assert_eq!(parse_rpm("SEARCHING...\r\nNO DATA\r\n>"), None);
        let dtcs = parse_dtcs("0: 43 07 20 05 00 00 00\r\n>", false);
        assert_eq!(dtcs.len(), 2);
        assert_eq!(dtcs[0].code, "P0720");
        assert_eq!(dtcs[1].code, "P0500");
        assert!(dtcs[0].description.contains("RE7R01A"));
    }

    #[test]
    fn parses_pending_dtc_and_jetta_checklist_alerts() {
        let pending = parse_dtcs("47 01 71 00 00", true);
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].code, "P0171");
        assert!(pending[0].pending);

        let snap = ObdSnapshot {
            rpm: 820.0,
            speed_kmh: 0,
            ect_c: 90,
            stft_pct: 6.2,
            ltft_pct: 14.8,
            throttle_pct: 12.0,
            maf_gps: 3.1,
            voltage_v: 13.9,
            readiness: ReadinessStatus {
                mil_on: false,
                dtc_count: 0,
                monitors_ready: 4,
                monitors_total: 8,
            },
            dtcs: pending,
        };
        let (items, alerts) = evaluate_jetta_checklist(&snap);
        assert_eq!(items.len(), 5);
        assert!(alerts.iter().any(|a| a.message.contains("LTFT")));
        assert!(alerts.iter().any(|a| a.message.contains("Readiness")));
    }
}
