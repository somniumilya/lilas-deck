use lilas_proto::NodeHealth;
use std::fs;
use std::path::Path;

pub fn collect_node_health(link_hint: &str) -> NodeHealth {
    let hostname = fs::read_to_string("/etc/hostname")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "lena".to_string());

    let load_1m = fs::read_to_string("/proc/loadavg")
        .ok()
        .and_then(|s| s.split_whitespace().next()?.parse::<f32>().ok())
        .unwrap_or(0.0);

    let (mem_used_mb, mem_total_mb) = read_meminfo();
    let battery_pct = read_battery_pct();
    let temp_c = read_thermal_c();

    NodeHealth {
        hostname,
        load_1m,
        mem_used_mb,
        mem_total_mb,
        battery_pct,
        temp_c,
        link_hint: link_hint.to_string(),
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

fn read_battery_pct() -> Option<u8> {
    let base = Path::new("/sys/class/power_supply");
    if let Ok(entries) = fs::read_dir(base) {
        for entry in entries.flatten().take(8) {
            let cap = entry.path().join("capacity");
            if let Ok(raw) = fs::read_to_string(cap) {
                if let Ok(v) = raw.trim().parse::<u8>() {
                    return Some(v);
                }
            }
        }
    }
    read_cached_battery_pct()
}

fn read_cached_battery_pct() -> Option<u8> {
    let home = std::env::var("HOME").ok()?;
    let path = Path::new(&home).join(".cache/lilas/battery_pct");
    let meta = fs::metadata(&path).ok()?;
    let modified = meta.modified().ok()?;
    let age = modified.elapsed().ok()?;
    if age.as_secs() > 180 {
        return None;
    }
    let raw = fs::read_to_string(&path).ok()?;
    let pct = raw.trim().parse::<u8>().ok()?;
    (pct <= 100).then_some(pct)
}

fn read_thermal_c() -> Option<f32> {
    let base = Path::new("/sys/class/thermal");
    let entries = fs::read_dir(base).ok()?;
    for entry in entries.flatten().take(12) {
        let tpath = entry.path().join("temp");
        if let Ok(raw) = fs::read_to_string(tpath) {
            if let Ok(milli) = raw.trim().parse::<i32>() {
                let c = if milli > 1000 { milli as f32 / 1000.0 } else { milli as f32 };
                if (10.0..=115.0).contains(&c) {
                    return Some(c);
                }
            }
        }
    }
    None
}
