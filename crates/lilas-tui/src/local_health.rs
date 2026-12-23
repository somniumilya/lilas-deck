use std::fs;
use std::path::Path;

#[derive(Debug, Clone)]
pub struct LocalHealth {
    pub hostname: String,
    pub load_1m: f32,
    pub mem_used_mb: u32,
    pub mem_total_mb: u32,
    pub battery_pct: Option<u8>,
    pub battery_status: String,
}

impl LocalHealth {
    pub fn collect() -> Self {
        let hostname = fs::read_to_string("/etc/hostname")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "alice".to_string());

        let load_1m = fs::read_to_string("/proc/loadavg")
            .ok()
            .and_then(|s| s.split_whitespace().next()?.parse::<f32>().ok())
            .unwrap_or(0.0);

        let (mem_used_mb, mem_total_mb) = read_meminfo();
        let (battery_pct, battery_status) = read_battery();

        Self {
            hostname,
            load_1m,
            mem_used_mb,
            mem_total_mb,
            battery_pct,
            battery_status,
        }
    }

    pub fn battery_badge(&self) -> String {
        match self.battery_pct {
            Some(pct) => {
                let tag = match self.battery_status.as_str() {
                    "Charging" => "CHR",
                    "Full" => "FULL",
                    "Discharging" => "BAT",
                    _ => "PWR",
                };
                format!("{tag} {pct}%")
            }
            None => "BAT N/D".to_string(),
        }
    }
}

fn read_meminfo() -> (u32, u32) {
    let Ok(txt) = fs::read_to_string("/proc/meminfo") else {
        return (0, 0);
    };
    let mut total_kb = 0u64;
    let mut avail_kb = 0u64;
    for line in txt.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total_kb = rest.split_whitespace().next().and_then(|v| v.parse().ok()).unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            avail_kb = rest.split_whitespace().next().and_then(|v| v.parse().ok()).unwrap_or(0);
        }
    }
    let used_kb = total_kb.saturating_sub(avail_kb);
    ((used_kb / 1024) as u32, (total_kb / 1024) as u32)
}

fn read_battery() -> (Option<u8>, String) {
    let base = Path::new("/sys/class/power_supply");
    let Ok(entries) = fs::read_dir(base) else {
        return (None, String::new());
    };
    for entry in entries.flatten() {
        let p = entry.path();
        let cap_path = p.join("capacity");
        if let Ok(raw) = fs::read_to_string(&cap_path) {
            if let Ok(pct) = raw.trim().parse::<u8>() {
                let status = fs::read_to_string(p.join("status"))
                    .map(|s| s.trim().to_string())
                    .unwrap_or_default();
                return (Some(pct), status);
            }
        }
    }
    (None, String::new())
}
