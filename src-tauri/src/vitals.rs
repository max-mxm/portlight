//! Health of the Mac for the menu bar: processor, memory, temperature, fans,
//! disk, network and battery, sampled every few seconds without starting any
//! process. The menu bar title shows the figures chosen in the settings; the
//! menu lists them all, and flags what deserves a look.
use crate::i18n::french;
use crate::{monitor, sensors};
use serde::Serialize;
use std::{
    ffi::{CStr, CString},
    sync::RwLock,
    time::Instant,
};

/// Figures the menu bar title can show, in display order.
pub const METRICS: &[&str] = &[
    "cpu",
    "memory",
    "temperature",
    "fan",
    "disk",
    "network",
    "battery",
];
pub const DEFAULT_METRICS: &[&str] = &["cpu", "memory", "temperature"];

static TITLE_METRICS: RwLock<Vec<String>> = RwLock::new(Vec::new());

/// Applied by the settings when they are loaded or saved.
pub fn set_title_metrics(metrics: &[String]) {
    if let Ok(mut current) = TITLE_METRICS.write() {
        *current = metrics.to_vec();
    }
}

pub fn title_metrics() -> Vec<String> {
    TITLE_METRICS.read().map(|m| m.clone()).unwrap_or_default()
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Vitals {
    /// None on the first sample: CPU needs two readings.
    pub cpu_percent: Option<f32>,
    pub memory_used: u64,
    pub memory_total: u64,
    /// "normal", "warning" or "critical".
    pub memory_pressure: &'static str,
    pub swap_used: u64,
    pub cpu_celsius: Option<f32>,
    pub cpu_max_celsius: Option<f32>,
    pub thermal_pressure: Option<&'static str>,
    /// Fastest fan. None: the Mac does not say; Some(0) with max: stopped.
    pub fan_rpm: Option<f32>,
    pub fan_max_rpm: Option<f32>,
    /// The Mac has no fan (MacBook Air).
    pub fanless: bool,
    pub gpu_percent: Option<f32>,
    pub power_watts: Option<f32>,
    pub disk_used: u64,
    pub disk_total: u64,
    /// Bytes per second over Wi-Fi and Ethernet; None on the first sample.
    pub download: Option<f64>,
    pub upload: Option<f64>,
    pub battery: Option<sensors::Battery>,
}

impl Vitals {
    pub fn memory_percent(&self) -> Option<f32> {
        (self.memory_total > 0)
            .then(|| (self.memory_used as f64 * 100.0 / self.memory_total as f64) as f32)
    }
    pub fn disk_percent(&self) -> Option<f32> {
        (self.disk_total > 0)
            .then(|| (self.disk_used as f64 * 100.0 / self.disk_total as f64) as f32)
    }
    pub fn disk_free(&self) -> u64 {
        self.disk_total.saturating_sub(self.disk_used)
    }
    pub fn fan_percent(&self) -> Option<f32> {
        let (rpm, max) = (self.fan_rpm?, self.fan_max_rpm.filter(|m| *m > 0.0)?);
        Some((rpm * 100.0 / max).clamp(0.0, 100.0))
    }
}

/// Keeps the previous counters between two samples.
#[derive(Default)]
pub struct Sampler {
    ticks: Option<[u32; 4]>,
    network: Option<(u64, u64, Instant)>,
}

impl Sampler {
    pub fn sample(&mut self) -> Vitals {
        let ticks = monitor::cpu_ticks();
        let cpu_percent = self.ticks.map(|before| {
            let (programs, kernel) = monitor::cpu_share(before, ticks);
            (programs + kernel).min(100.0)
        });
        self.ticks = Some(ticks);
        let now = Instant::now();
        let (download, upload) = match network_bytes() {
            Some((received, sent)) => {
                let rates = self.network.and_then(|(r, s, at)| {
                    let seconds = now.duration_since(at).as_secs_f64();
                    (seconds > 0.0).then(|| {
                        (
                            received.saturating_sub(r) as f64 / seconds,
                            sent.saturating_sub(s) as f64 / seconds,
                        )
                    })
                });
                self.network = Some((received, sent, now));
                (rates.map(|r| r.0), rates.map(|r| r.1))
            }
            None => (None, None),
        };
        let page = monitor::sysctl::<u64>("hw.pagesize").unwrap_or(16384);
        let swap = monitor::sysctl::<libc::xsw_usage>("vm.swapusage");
        let sensors = sensors::read();
        let fastest = sensors.fans.as_ref().and_then(|fans| {
            fans.iter()
                .max_by(|a, b| a.rpm.total_cmp(&b.rpm))
                .map(|f| (f.rpm, f.max_rpm))
        });
        let (disk_used, disk_total) = disk().unwrap_or_default();
        Vitals {
            cpu_percent,
            memory_used: monitor::memory_used(page),
            memory_total: monitor::sysctl::<u64>("hw.memsize").unwrap_or(0),
            memory_pressure: match monitor::sysctl::<i32>("kern.memorystatus_vm_pressure_level") {
                Some(4) => "critical",
                Some(2) => "warning",
                _ => "normal",
            },
            swap_used: swap.map(|s| s.xsu_used).unwrap_or(0),
            cpu_celsius: sensors.cpu_celsius,
            cpu_max_celsius: sensors.cpu_max_celsius,
            thermal_pressure: sensors.thermal_pressure,
            fan_rpm: fastest.map(|f| f.0),
            fan_max_rpm: fastest.map(|f| f.1),
            fanless: sensors.fans.as_ref().is_some_and(|f| f.is_empty()),
            gpu_percent: sensors.gpu_percent,
            power_watts: sensors.power_watts,
            disk_used,
            disk_total,
            download,
            upload,
            battery: sensors::battery(),
        }
    }
}

/// Used and total bytes of the startup disk, as the Finder counts them:
/// what the APFS container can still give is free.
fn disk() -> Option<(u64, u64)> {
    for path in ["/System/Volumes/Data", "/"] {
        let path = CString::new(path).ok()?;
        let mut stats: libc::statfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statfs(path.as_ptr(), &mut stats) } == 0 {
            let block = stats.f_bsize as u64;
            let total = stats.f_blocks * block;
            let free = stats.f_bavail * block;
            return Some((total.saturating_sub(free), total));
        }
    }
    None
}

/// Bytes received and sent since boot by the Wi-Fi and Ethernet interfaces
/// (en0, en1…): VPN tunnels carry the same traffic again.
fn network_bytes() -> Option<(u64, u64)> {
    let mut mib = [libc::CTL_NET, libc::PF_ROUTE, 0, 0, libc::NET_RT_IFLIST2, 0];
    let mut size = 0usize;
    let status = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as u32,
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if status != 0 || size == 0 {
        return None;
    }
    let mut buffer = vec![0u8; size];
    let status = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as u32,
            buffer.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if status != 0 {
        return None;
    }
    let (mut received, mut sent) = (0u64, 0u64);
    let mut offset = 0;
    let header = std::mem::size_of::<libc::if_msghdr2>();
    while offset + 4 <= size {
        let length = u16::from_ne_bytes([buffer[offset], buffer[offset + 1]]) as usize;
        if length == 0 {
            break;
        }
        let kind = buffer[offset + 3];
        if kind == libc::RTM_IFINFO2 as u8 && offset + header <= size {
            // Packed structure: read it without assuming alignment.
            let message: libc::if_msghdr2 =
                unsafe { std::ptr::read_unaligned(buffer.as_ptr().add(offset).cast()) };
            let index = message.ifm_index as u32;
            let mut name = [0 as libc::c_char; libc::IF_NAMESIZE];
            let named = !unsafe { libc::if_indextoname(index, name.as_mut_ptr()) }.is_null();
            if named {
                let name = unsafe { CStr::from_ptr(name.as_ptr()) };
                if name.to_bytes().starts_with(b"en") {
                    let data = message.ifm_data;
                    received += data.ifi_ibytes;
                    sent += data.ifi_obytes;
                }
            }
        }
        offset += length;
    }
    Some((received, sent))
}

/// Something that deserves a look, worst first.
#[derive(Clone, Debug, PartialEq)]
pub enum Alert {
    Memory(&'static str),
    Thermal(&'static str),
    Hot(f32),
    DiskFull(u64),
    BatteryLow(f32),
}

const HOT_CELSIUS: f32 = 95.0;
/// Below this share of the disk, or 10 GB, macOS starts to struggle.
const DISK_FREE_SHARE: f64 = 0.05;
const DISK_FREE_BYTES: u64 = 10_000_000_000;

pub fn alerts(v: &Vitals) -> Vec<Alert> {
    let mut alerts = Vec::new();
    if v.memory_pressure != "normal" {
        alerts.push(Alert::Memory(v.memory_pressure));
    }
    if let Some(level @ ("heavy" | "critical")) = v.thermal_pressure {
        alerts.push(Alert::Thermal(level));
    } else if let Some(max) = v.cpu_max_celsius.filter(|t| *t >= HOT_CELSIUS) {
        alerts.push(Alert::Hot(max));
    }
    let free = v.disk_free();
    if v.disk_total > 0
        && (free < DISK_FREE_BYTES || (free as f64) < v.disk_total as f64 * DISK_FREE_SHARE)
    {
        alerts.push(Alert::DiskFull(free));
    }
    if let Some(b) = v.battery.filter(|b| !b.plugged && b.percent <= 15.0) {
        alerts.push(Alert::BatteryLow(b.percent));
    }
    alerts
}

// Formatting in the current language: 12.3% / 12,3 %, GB / Go.

fn decimal(value: f64, digits: usize) -> String {
    let text = format!("{value:.digits$}");
    if french() {
        text.replace('.', ",")
    } else {
        text
    }
}

fn percent(value: f32) -> String {
    let n = value.round() as i64;
    if french() {
        format!("{n}\u{202f}%")
    } else {
        format!("{n}%")
    }
}

fn thousands(value: f32) -> String {
    let digits = (value.round() as u64).to_string();
    let separator = if french() { "\u{202f}" } else { "," };
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push_str(separator);
        }
        out.push(c);
    }
    out
}

/// Memory in binary units, like Activity Monitor.
fn binary(bytes: u64) -> String {
    let gb = bytes as f64 / 1024f64.powi(3);
    let unit = if french() { "Go" } else { "GB" };
    if gb >= 100.0 {
        format!("{} {unit}", decimal(gb, 0))
    } else {
        format!("{} {unit}", decimal(gb, 1))
    }
}

/// Disk in decimal units, like the Finder.
fn storage(bytes: u64) -> String {
    let gb = bytes as f64 / 1e9;
    if gb >= 1000.0 {
        format!(
            "{} {}",
            decimal(gb / 1000.0, 1),
            if french() { "To" } else { "TB" }
        )
    } else {
        format!(
            "{} {}",
            decimal(gb, if gb >= 100.0 { 0 } else { 1 }),
            if french() { "Go" } else { "GB" }
        )
    }
}

/// Network rate: "1.2 MB/s", "35 kB/s".
pub fn rate(bytes_per_second: f64) -> String {
    let fr = french();
    let (value, unit) = if bytes_per_second >= 1e6 {
        (bytes_per_second / 1e6, if fr { "Mo/s" } else { "MB/s" })
    } else {
        (bytes_per_second / 1e3, if fr { "ko/s" } else { "kB/s" })
    };
    let digits = if value < 10.0 && bytes_per_second >= 1e6 {
        1
    } else {
        0
    };
    format!("{} {unit}", decimal(value, digits))
}

/// Short rate for the title: "1.2M", "35K", "0K".
pub fn short_rate(bytes_per_second: f64) -> String {
    if bytes_per_second >= 1e6 {
        let value = bytes_per_second / 1e6;
        format!("{}M", decimal(value, if value < 10.0 { 1 } else { 0 }))
    } else {
        format!("{}K", decimal(bytes_per_second / 1e3, 0))
    }
}

fn celsius(value: f32) -> String {
    format!("{}\u{a0}°C", value.round() as i64)
}

fn pick(en: &'static str, fr: &'static str) -> &'static str {
    if french() {
        fr
    } else {
        en
    }
}

fn pressure_word(level: &str) -> &'static str {
    match level {
        "warning" => pick("high pressure", "pression élevée"),
        "critical" => pick("critical pressure", "pression critique"),
        _ => pick("normal pressure", "pression normale"),
    }
}

fn thermal_word(level: &str) -> &'static str {
    match level {
        "moderate" => pick("warm", "chaud"),
        "heavy" => pick("throttled", "ralenti"),
        "critical" => pick("critical", "critique"),
        _ => pick("normal", "normal"),
    }
}

pub fn alert_text(alert: &Alert) -> String {
    match alert {
        Alert::Memory(level) => {
            let level = pressure_word(level);
            if french() {
                format!("Mémoire saturée : {level}")
            } else {
                format!("Memory is short: {level}")
            }
        }
        Alert::Thermal(level) => {
            let level = thermal_word(level);
            if french() {
                format!("Mac trop chaud : {level} par macOS")
            } else {
                format!("Mac too hot: {level} by macOS")
            }
        }
        Alert::Hot(max) => {
            let max = celsius(*max);
            if french() {
                format!("Processeur très chaud : {max}")
            } else {
                format!("Processor very hot: {max}")
            }
        }
        Alert::DiskFull(free) => {
            let free = storage(*free);
            if french() {
                format!("Disque presque plein : {free} libres")
            } else {
                format!("Disk almost full: {free} free")
            }
        }
        Alert::BatteryLow(level) => {
            let level = percent(*level);
            if french() {
                format!("Batterie faible : {level}")
            } else {
                format!("Battery low: {level}")
            }
        }
    }
}

/// One figure of the title, or None when the Mac does not expose it.
fn title_part(metric: &str, v: &Vitals) -> Option<String> {
    Some(match metric {
        "cpu" => format!("CPU {}", percent(v.cpu_percent?)),
        "memory" => format!("RAM {}", percent(v.memory_percent()?)),
        "temperature" => format!("{}°", v.cpu_celsius?.round() as i64),
        "fan" => format!("{} {}", pick("Fan", "Ventil."), percent(v.fan_percent()?)),
        "disk" => format!("{} {}", pick("Disk", "Disque"), percent(v.disk_percent()?)),
        "network" => format!("↓{} ↑{}", short_rate(v.download?), short_rate(v.upload?)),
        "battery" => format!("{} {}", pick("Bat.", "Batt."), percent(v.battery?.percent)),
        _ => return None,
    })
}

/// Menu bar title: the chosen figures, with a warning sign when something
/// deserves a look.
pub fn title(v: &Vitals, metrics: &[String]) -> String {
    let parts: Vec<String> = METRICS
        .iter()
        .filter(|m| metrics.iter().any(|x| x == *m))
        .filter_map(|m| title_part(m, v))
        .collect();
    let warn = if alerts(v).is_empty() { "" } else { "⚠︎ " };
    format!("{warn}{}", parts.join("  "))
}

/// Lines of the menu, with a stable id each so that they update in place.
pub fn lines(v: &Vitals) -> Vec<(&'static str, String)> {
    let fr = french();
    let mut lines = Vec::new();
    let label = |en: &str, frl: &str| {
        if fr {
            format!("{frl} : ")
        } else {
            format!("{en}: ")
        }
    };
    let dash = "—".to_string();
    lines.push((
        "cpu",
        format!(
            "{}{}{}",
            label("Processor", "Processeur"),
            v.cpu_percent.map(percent).unwrap_or(dash.clone()),
            v.gpu_percent
                .map(|g| format!(" · GPU {}", percent(g)))
                .unwrap_or_default()
        ),
    ));
    lines.push((
        "memory",
        format!(
            "{}{} — {} {} {} · {}{}",
            label("Memory", "Mémoire"),
            v.memory_percent().map(percent).unwrap_or(dash.clone()),
            binary(v.memory_used),
            pick("of", "sur"),
            binary(v.memory_total),
            pressure_word(v.memory_pressure),
            if v.swap_used > 0 {
                format!(" · swap {}", binary(v.swap_used))
            } else {
                String::new()
            }
        ),
    ));
    lines.push((
        "temperature",
        match v.cpu_celsius {
            Some(average) => format!(
                "{}{}{}{}",
                label("Temperature", "Température"),
                celsius(average),
                v.cpu_max_celsius
                    .map(|m| format!(" (max {})", celsius(m)))
                    .unwrap_or_default(),
                v.thermal_pressure
                    .map(|p| format!(" · {}", thermal_word(p)))
                    .unwrap_or_default()
            ),
            None => format!(
                "{}{}",
                label("Temperature", "Température"),
                pick("not exposed by this Mac", "non exposée par ce Mac")
            ),
        },
    ));
    lines.push((
        "fan",
        format!(
            "{}{}",
            label("Fan", "Ventilateur"),
            if v.fanless {
                pick("none on this Mac", "aucun sur ce Mac").to_string()
            } else {
                match (v.fan_rpm, v.fan_percent()) {
                    (Some(rpm), _) if rpm < 1.0 => pick("stopped", "arrêté").to_string(),
                    (Some(rpm), Some(share)) => format!(
                        "{} {} — {} {}",
                        thousands(rpm),
                        pick("rpm", "tr/min"),
                        percent(share),
                        pick("of max", "du max")
                    ),
                    (Some(rpm), None) => format!("{} {}", thousands(rpm), pick("rpm", "tr/min")),
                    _ => pick("not exposed by this Mac", "non exposé par ce Mac").to_string(),
                }
            }
        ),
    ));
    if v.disk_total > 0 {
        lines.push((
            "disk",
            format!(
                "{}{} — {} {} {}",
                label("Disk", "Disque"),
                v.disk_percent().map(percent).unwrap_or(dash.clone()),
                storage(v.disk_free()),
                pick("free of", "libres sur"),
                storage(v.disk_total)
            ),
        ));
    }
    lines.push((
        "network",
        format!(
            "{}{}",
            label("Network", "Réseau"),
            match (v.download, v.upload) {
                (Some(down), Some(up)) => format!("↓ {}  ↑ {}", rate(down), rate(up)),
                _ => dash.clone(),
            }
        ),
    ));
    if let Some(b) = v.battery {
        let state = if b.charging {
            pick("charging", "en charge")
        } else if b.plugged {
            pick("plugged in", "branchée")
        } else {
            pick("on battery", "sur batterie")
        };
        lines.push((
            "battery",
            format!(
                "{}{} · {state}",
                label("Battery", "Batterie"),
                percent(b.percent)
            ),
        ));
    }
    if let Some(watts) = v.power_watts {
        lines.push((
            "power",
            format!(
                "{}{} W",
                label("Power", "Puissance"),
                decimal(watts as f64, 0)
            ),
        ));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vitals() -> Vitals {
        Vitals {
            cpu_percent: Some(23.4),
            memory_used: 10 * 1024u64.pow(3),
            memory_total: 16 * 1024u64.pow(3),
            memory_pressure: "normal",
            swap_used: 0,
            cpu_celsius: Some(52.4),
            cpu_max_celsius: Some(68.0),
            thermal_pressure: Some("nominal"),
            fan_rpm: Some(2400.0),
            fan_max_rpm: Some(6000.0),
            fanless: false,
            gpu_percent: Some(12.0),
            power_watts: Some(18.2),
            disk_used: 400_000_000_000,
            disk_total: 494_000_000_000,
            download: Some(1_234_000.0),
            upload: Some(35_000.0),
            battery: Some(sensors::Battery {
                percent: 80.0,
                charging: false,
                plugged: true,
            }),
        }
    }

    fn all() -> Vec<String> {
        METRICS.iter().map(|m| m.to_string()).collect()
    }

    #[test]
    fn writes_the_title() {
        let v = vitals();
        assert_eq!(
            title(&v, &["memory".into(), "cpu".into()]),
            "CPU 23%  RAM 63%",
            "always in the same order"
        );
        assert_eq!(
            title(&v, &all()),
            "CPU 23%  RAM 63%  52°  Fan 40%  Disk 81%  ↓1.2M ↑35K  Bat. 80%"
        );
        // A figure the Mac does not expose is left out, never guessed.
        let first = Vitals {
            cpu_percent: None,
            download: None,
            ..vitals()
        };
        assert_eq!(
            title(&first, &["cpu".into(), "network".into(), "memory".into()]),
            "RAM 63%"
        );
        assert_eq!(title(&v, &[]), "");
    }

    #[test]
    fn warns_when_something_needs_a_look() {
        let v = vitals();
        assert!(alerts(&v).is_empty());
        let bad = Vitals {
            memory_pressure: "critical",
            thermal_pressure: Some("heavy"),
            disk_used: 490_000_000_000,
            battery: Some(sensors::Battery {
                percent: 9.0,
                charging: false,
                plugged: false,
            }),
            ..v.clone()
        };
        assert_eq!(
            alerts(&bad),
            vec![
                Alert::Memory("critical"),
                Alert::Thermal("heavy"),
                Alert::DiskFull(4_000_000_000),
                Alert::BatteryLow(9.0)
            ]
        );
        assert!(title(&bad, &["cpu".into()]).starts_with("⚠︎ CPU"));
        let hot = Vitals {
            cpu_max_celsius: Some(99.0),
            ..v
        };
        assert_eq!(alerts(&hot), vec![Alert::Hot(99.0)]);
    }

    #[test]
    fn lists_every_figure_in_the_menu() {
        let text: Vec<String> = lines(&vitals()).into_iter().map(|(_, t)| t).collect();
        assert_eq!(text[0], "Processor: 23% · GPU 12%");
        assert_eq!(
            text[1],
            "Memory: 63% — 10.0 GB of 16.0 GB · normal pressure"
        );
        assert_eq!(text[2], "Temperature: 52\u{a0}°C (max 68\u{a0}°C) · normal");
        assert_eq!(text[3], "Fan: 2,400 rpm — 40% of max");
        assert_eq!(text[4], "Disk: 81% — 94.0 GB free of 494 GB");
        assert_eq!(text[5], "Network: ↓ 1.2 MB/s  ↑ 35 kB/s");
        assert_eq!(text[6], "Battery: 80% · plugged in");
        assert_eq!(text[7], "Power: 18 W");
        let quiet = Vitals {
            fan_rpm: Some(0.0),
            ..vitals()
        };
        assert_eq!(lines(&quiet)[3].1, "Fan: stopped");
    }

    #[test]
    fn formats_rates() {
        assert_eq!(rate(1_234_000.0), "1.2 MB/s");
        assert_eq!(rate(35_400.0), "35 kB/s");
        assert_eq!(rate(25_000_000.0), "25 MB/s");
        assert_eq!(short_rate(800.0), "1K");
        assert_eq!(short_rate(12_600_000.0), "13M");
    }

    #[test]
    fn samples_this_mac() {
        let mut sampler = Sampler::default();
        let first = sampler.sample();
        assert_eq!(first.cpu_percent, None);
        assert!(first.memory_total > 0);
        assert!(first.disk_total > 0 && first.disk_used <= first.disk_total);
        std::thread::sleep(std::time::Duration::from_millis(200));
        let second = sampler.sample();
        assert!(second.cpu_percent.is_some());
        assert!(second.download.is_some());
    }
}
