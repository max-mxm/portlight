//! Android devices seen by this Mac: what ADB lists (phones, emulators),
//! the emulators (AVD) installed, and the Android phones plugged in over USB
//! that ADB does not see (USB debugging off, charge-only cable…).
use crate::i18n::l;
use crate::process;
use crate::tr;
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const ADB_TIMEOUT: Duration = Duration::from_secs(5);
const SHELL_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Transport {
    Usb,
    Wifi,
    Emulator,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum DeviceState {
    /// Authorized and booted: ready for `adb`.
    Ready,
    /// Authorized, Android still starting.
    Booting,
    /// Waiting for the "Allow USB debugging?" prompt on the phone.
    Unauthorized,
    Offline,
    /// The Mac user cannot open the USB device.
    NoPermissions,
    Recovery,
    Bootloader,
    Sideload,
    /// Plugged in over USB, invisible to ADB.
    UsbOnly,
    Unknown,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AndroidDevice {
    /// ADB serial, or the USB serial number for a phone ADB does not see.
    pub serial: String,
    pub transport: Transport,
    pub state: DeviceState,
    pub model: Option<String>,
    pub manufacturer: Option<String>,
    pub android_version: Option<String>,
    pub sdk: Option<u32>,
    /// AVD of a running emulator.
    pub avd: Option<String>,
    /// Console port of an emulator (emulator-5554 → 5554).
    pub port: Option<u16>,
    pub battery: Option<u8>,
    pub charging: Option<bool>,
    /// Phone seen over USB without ADB: it exposes an ADB interface.
    pub adb_interface: bool,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Avd {
    pub name: String,
    pub display_name: String,
    /// "android-37.2" → "37.2".
    pub api: Option<String>,
    pub device: Option<String>,
    pub abi: Option<String>,
    pub tag: Option<String>,
    pub running: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AndroidSnapshot {
    pub adb_path: Option<String>,
    pub emulator_path: Option<String>,
    pub devices: Vec<AndroidDevice>,
    pub avds: Vec<Avd>,
    pub warnings: Vec<String>,
    pub scanned_at: u64,
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

/// SDK folders, in order: environment (absent when opened from the Finder),
/// then the Android Studio default.
fn sdk_roots() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = ["ANDROID_HOME", "ANDROID_SDK_ROOT"]
        .iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .collect();
    if let Some(home) = home() {
        roots.push(home.join("Library/Android/sdk"));
    }
    roots
}

fn first_file(candidates: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    candidates.into_iter().find(|p| p.is_file())
}

pub fn adb_path() -> Option<PathBuf> {
    first_file(
        sdk_roots()
            .into_iter()
            .map(|r| r.join("platform-tools/adb"))
            .chain(["/opt/homebrew/bin/adb", "/usr/local/bin/adb"].map(PathBuf::from)),
    )
}

pub fn emulator_path() -> Option<PathBuf> {
    first_file(
        sdk_roots()
            .into_iter()
            .map(|r| r.join("emulator/emulator"))
            .chain(
                [
                    "/opt/homebrew/share/android-commandlinetools/emulator/emulator",
                    "/usr/local/share/android-commandlinetools/emulator/emulator",
                ]
                .map(PathBuf::from),
            ),
    )
}

fn avd_home() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("ANDROID_AVD_HOME") {
        return Some(PathBuf::from(dir));
    }
    if let Some(dir) = std::env::var_os("ANDROID_USER_HOME") {
        return Some(PathBuf::from(dir).join("avd"));
    }
    home().map(|h| h.join(".android/avd"))
}

/// `key=value` lines of an AVD .ini file.
pub fn parse_ini(text: &str) -> HashMap<String, String> {
    text.lines()
        .filter_map(|line| line.split_once('='))
        .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
        .collect()
}

fn read_ini(path: &Path) -> HashMap<String, String> {
    fs::read_to_string(path)
        .map(|t| parse_ini(&t))
        .unwrap_or_default()
}

fn non_empty(value: Option<&String>) -> Option<String> {
    value.filter(|v| !v.is_empty()).cloned()
}

/// Builds an AVD from its `<name>.ini` and its `config.ini`.
pub fn avd_from(
    name: &str,
    index: &HashMap<String, String>,
    config: &HashMap<String, String>,
) -> Avd {
    let target = index.get("target").or_else(|| config.get("target"));
    Avd {
        name: name.to_owned(),
        // Android Studio shows "Medium_Phone" as "Medium Phone".
        display_name: non_empty(config.get("avd.ini.displayname"))
            .unwrap_or_else(|| name.to_owned())
            .replace('_', " "),
        api: target.map(|t| t.trim_start_matches("android-").to_owned()),
        device: non_empty(config.get("hw.device.name")),
        abi: non_empty(config.get("abi.type")),
        tag: non_empty(config.get("tag.display")),
        running: false,
    }
}

/// Installed emulators, sorted by name.
pub fn avds() -> Vec<Avd> {
    let Some(dir) = avd_home() else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut list: Vec<Avd> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "ini"))
        .filter_map(|p| {
            let name = p.file_stem()?.to_str()?.to_owned();
            let index = read_ini(&p);
            let folder = index
                .get("path")
                .map(PathBuf::from)
                .filter(|f| f.is_dir())
                .unwrap_or_else(|| dir.join(format!("{name}.avd")));
            let config = read_ini(&folder.join("config.ini"));
            Some(avd_from(&name, &index, &config))
        })
        .collect();
    list.sort_by_key(|a| a.display_name.to_lowercase());
    list
}

/// One line of `adb devices -l`.
#[derive(Debug, PartialEq)]
pub struct Listed {
    pub serial: String,
    pub state: DeviceState,
    pub usb: bool,
    pub model: Option<String>,
}

fn state_of(word: &str) -> DeviceState {
    match word {
        "device" => DeviceState::Ready,
        "unauthorized" => DeviceState::Unauthorized,
        "offline" | "connecting" | "authorizing" => DeviceState::Offline,
        "recovery" | "rescue" => DeviceState::Recovery,
        "bootloader" => DeviceState::Bootloader,
        "sideload" => DeviceState::Sideload,
        _ => DeviceState::Unknown,
    }
}

/// Parses `adb devices -l`.
pub fn parse_devices(text: &str) -> Vec<Listed> {
    text.lines()
        .filter(|line| !line.starts_with('*') && !line.starts_with("List of devices"))
        .filter_map(|line| {
            let (serial, rest) = line.trim().split_once(char::is_whitespace)?;
            let rest = rest.trim_start();
            let (state, extra) = if let Some(after) = rest.strip_prefix("no permissions") {
                (DeviceState::NoPermissions, after)
            } else {
                let (word, extra) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
                (state_of(word), extra)
            };
            let field = |key: &str| {
                extra
                    .split_whitespace()
                    .find_map(|token| token.strip_prefix(key))
                    .map(str::to_owned)
            };
            Some(Listed {
                serial: serial.to_owned(),
                state,
                usb: field("usb:").is_some(),
                model: field("model:").map(|m| m.replace('_', " ")),
            })
        })
        .collect()
}

pub fn transport_of(serial: &str, usb: bool) -> Transport {
    if serial.starts_with("emulator-") {
        Transport::Emulator
    } else if usb {
        Transport::Usb
    } else if serial.contains(':') || serial.contains("._adb-tls-connect.") {
        Transport::Wifi
    } else {
        Transport::Usb
    }
}

/// `[key]: [value]` lines of `getprop`.
pub fn parse_props(text: &str) -> HashMap<String, String> {
    text.lines()
        .filter_map(|line| {
            let (key, value) = line.trim().split_once("]: [")?;
            Some((
                key.strip_prefix('[')?.to_owned(),
                value.strip_suffix(']')?.to_owned(),
            ))
        })
        .collect()
}

/// Level (percent) and charging state from `dumpsys battery`.
pub fn parse_battery(text: &str) -> (Option<u8>, Option<bool>) {
    let mut level = None;
    let mut status = None;
    let mut powered = false;
    for line in text.lines() {
        let Some((key, value)) = line.trim().split_once(": ") else {
            continue;
        };
        match key {
            "level" => level = value.parse::<u8>().ok().map(|v| v.min(100)),
            // 2: charging, 5: full.
            "status" => status = value.parse::<u8>().ok(),
            "AC powered" | "USB powered" | "Wireless powered" | "Dock powered"
                if value == "true" =>
            {
                powered = true
            }
            _ => {}
        }
    }
    let charging = status.map(|s| s == 2 || (s == 5 && powered));
    (level, charging)
}

/// A USB device of this Mac, with the interfaces it exposes.
#[derive(Debug, Default, PartialEq)]
pub struct UsbDevice {
    pub vendor: u32,
    pub product_name: Option<String>,
    pub vendor_name: Option<String>,
    pub serial: Option<String>,
    pub location: Option<u64>,
    /// (class, subclass, protocol)
    pub interfaces: Vec<(u32, u32, u32)>,
}

/// USB vendors of Android phones and tablets.
const ANDROID_VENDORS: &[u32] = &[
    0x18d1, // Google
    0x04e8, // Samsung
    0x2717, // Xiaomi
    0x2a70, // OnePlus
    0x22b8, // Motorola
    0x12d1, // Huawei
    0x0fce, // Sony
    0x1004, // LG
    0x0bb4, // HTC
    0x22d9, // OPPO, realme
    0x2d95, // vivo
    0x0b05, // ASUS
    0x17ef, // Lenovo
    0x19d2, // ZTE
    0x2ae5, // Fairphone
    0x2e04, // HMD (Nokia)
    0x1bbb, // TCL, Alcatel
    0x2a45, // Meizu
    0x1949, // Amazon
    0x0e8d, // MediaTek
    0x05c6, // Qualcomm
];

const ADB_INTERFACE: (u32, u32, u32) = (0xff, 0x42, 0x01);

impl UsbDevice {
    /// An Android phone: known vendor and nothing of a disk, keyboard or hub.
    pub fn is_android(&self) -> bool {
        self.interfaces.contains(&ADB_INTERFACE)
            || (ANDROID_VENDORS.contains(&self.vendor)
                && !self
                    .interfaces
                    .iter()
                    .any(|(class, ..)| matches!(class, 3 | 8 | 9)))
    }
}

fn quoted(value: &str) -> Option<String> {
    value
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .map(str::to_owned)
        .filter(|v| !v.is_empty())
}

/// Parses `ioreg -r -c IOUSBHostDevice -l -w0`: devices and their interfaces,
/// each property attached to the node above it.
pub fn parse_ioreg(text: &str) -> Vec<UsbDevice> {
    enum Node {
        Device(usize),
        Interface(usize, usize),
        Other,
    }
    let mut devices: Vec<UsbDevice> = Vec::new();
    // (column of "+-o", device index) of the devices above the current line.
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let mut node = Node::Other;
    for line in text.lines() {
        if let Some(column) = line.find("+-o ") {
            while stack.last().is_some_and(|(c, _)| *c >= column) {
                stack.pop();
            }
            node = if line.contains("<class IOUSBHostDevice,") {
                devices.push(UsbDevice::default());
                stack.push((column, devices.len() - 1));
                Node::Device(devices.len() - 1)
            } else if line.contains("<class IOUSBHostInterface,") {
                match stack.last() {
                    Some(&(_, device)) => {
                        devices[device].interfaces.push((u32::MAX, 0, 0));
                        Node::Interface(device, devices[device].interfaces.len() - 1)
                    }
                    None => Node::Other,
                }
            } else {
                Node::Other
            };
            continue;
        }
        let Some((key, value)) = line
            .trim_start_matches([' ', '|'])
            .split_once(" = ")
            .and_then(|(k, v)| Some((quoted(k)?, v.trim())))
        else {
            continue;
        };
        let number = || value.parse::<u64>().ok();
        match node {
            Node::Device(i) => {
                let device = &mut devices[i];
                match key.as_str() {
                    "idVendor" => device.vendor = number().unwrap_or(0) as u32,
                    "USB Product Name" => device.product_name = quoted(value),
                    "USB Vendor Name" => device.vendor_name = quoted(value),
                    "USB Serial Number" | "kUSBSerialNumberString" => {
                        if device.serial.is_none() {
                            device.serial = quoted(value)
                        }
                    }
                    "locationID" => device.location = number(),
                    _ => {}
                }
            }
            Node::Interface(device, i) => {
                let entry = &mut devices[device].interfaces[i];
                let n = number().unwrap_or(0) as u32;
                match key.as_str() {
                    "bInterfaceClass" => entry.0 = n,
                    "bInterfaceSubClass" => entry.1 = n,
                    "bInterfaceProtocol" => entry.2 = n,
                    _ => {}
                }
            }
            Node::Other => {}
        }
    }
    let mut seen = HashSet::new();
    devices.retain(|d| d.location.is_none_or(|l| seen.insert(l)));
    devices
}

fn usb_devices() -> Vec<UsbDevice> {
    process::output(
        "/usr/sbin/ioreg",
        &["-r", "-c", "IOUSBHostDevice", "-l", "-w0"],
        Duration::from_secs(3),
    )
    .map(|text| parse_ioreg(&text))
    .unwrap_or_default()
}

fn adb(adb: &str, args: &[&str], timeout: Duration) -> Result<String, String> {
    process::output(adb, args, timeout)
}

/// Model, Android version and battery of an authorized device.
fn describe(adb_path: &str, listed: Listed) -> AndroidDevice {
    let transport = transport_of(&listed.serial, listed.usb);
    let mut device = AndroidDevice {
        port: listed
            .serial
            .strip_prefix("emulator-")
            .and_then(|p| p.parse().ok()),
        serial: listed.serial,
        transport,
        state: listed.state,
        model: listed.model,
        manufacturer: None,
        android_version: None,
        sdk: None,
        avd: None,
        battery: None,
        charging: None,
        adb_interface: false,
    };
    if device.state != DeviceState::Ready {
        return device;
    }
    let serial = device.serial.clone();
    let props = adb(
        adb_path,
        &["-s", &serial, "shell", "getprop"],
        SHELL_TIMEOUT,
    )
    .map(|t| parse_props(&t))
    .unwrap_or_default();
    let prop = |key: &str| non_empty(props.get(key));
    if !props.is_empty() && prop("sys.boot_completed").as_deref() != Some("1") {
        device.state = DeviceState::Booting;
    }
    device.model = prop("ro.product.model").or(device.model);
    device.manufacturer = prop("ro.product.manufacturer");
    device.android_version = prop("ro.build.version.release");
    device.sdk = prop("ro.build.version.sdk").and_then(|v| v.parse().ok());
    if transport == Transport::Emulator {
        device.avd = prop("ro.boot.qemu.avd_name")
            .or_else(|| prop("ro.kernel.qemu.avd_name"))
            .or_else(|| {
                adb(
                    adb_path,
                    &["-s", &serial, "emu", "avd", "name"],
                    SHELL_TIMEOUT,
                )
                .ok()
                .and_then(|t| t.lines().next().map(|l| l.trim().to_owned()))
                .filter(|n| !n.is_empty() && n != "OK")
            });
    } else if device.state == DeviceState::Ready {
        let battery = adb(
            adb_path,
            &["-s", &serial, "shell", "dumpsys", "battery"],
            SHELL_TIMEOUT,
        )
        .map(|t| parse_battery(&t))
        .unwrap_or_default();
        (device.battery, device.charging) = battery;
    }
    device
}

/// A phone plugged in over USB that ADB does not list.
fn usb_only(usb: UsbDevice) -> AndroidDevice {
    AndroidDevice {
        adb_interface: usb.interfaces.contains(&ADB_INTERFACE),
        serial: usb.serial.unwrap_or_default(),
        transport: Transport::Usb,
        state: DeviceState::UsbOnly,
        model: usb.product_name,
        manufacturer: usb.vendor_name,
        android_version: None,
        sdk: None,
        avd: None,
        port: None,
        battery: None,
        charging: None,
    }
}

/// Merges ADB devices, USB phones ADB does not see, and installed emulators.
pub fn merge(
    devices: Vec<AndroidDevice>,
    usb: Vec<UsbDevice>,
    mut avds: Vec<Avd>,
) -> (Vec<AndroidDevice>, Vec<Avd>) {
    let known: HashSet<&str> = devices.iter().map(|d| d.serial.as_str()).collect();
    let unseen: Vec<AndroidDevice> = usb
        .into_iter()
        .filter(|u| u.is_android())
        .filter(|u| u.serial.as_deref().is_none_or(|s| !known.contains(s)))
        .map(usb_only)
        .collect();
    let running: HashSet<String> = devices.iter().filter_map(|d| d.avd.clone()).collect();
    for avd in &mut avds {
        avd.running = running.contains(&avd.name);
    }
    let mut all = devices;
    all.extend(unseen);
    (all, avds)
}

pub fn snapshot() -> AndroidSnapshot {
    let adb_path = adb_path();
    let mut warnings = Vec::new();
    let listed = match &adb_path {
        Some(path) => match adb(&path.to_string_lossy(), &["devices", "-l"], ADB_TIMEOUT) {
            Ok(text) => parse_devices(&text),
            Err(e) => {
                warnings.push(tr!("ADB did not answer: {e}", "ADB ne répond pas : {e}"));
                Vec::new()
            }
        },
        None => Vec::new(),
    };
    let devices: Vec<AndroidDevice> = match &adb_path {
        Some(path) => {
            let path = path.to_string_lossy().into_owned();
            // One getprop per device, in parallel: a slow phone does not hold the others.
            let handles: Vec<_> = listed
                .into_iter()
                .map(|l| {
                    let path = path.clone();
                    thread::spawn(move || describe(&path, l))
                })
                .collect();
            handles.into_iter().filter_map(|h| h.join().ok()).collect()
        }
        None => Vec::new(),
    };
    let (devices, avds) = merge(devices, usb_devices(), avds());
    AndroidSnapshot {
        adb_path: adb_path.map(|p| p.to_string_lossy().into_owned()),
        emulator_path: emulator_path().map(|p| p.to_string_lossy().into_owned()),
        devices,
        avds,
        warnings,
        scanned_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64,
    }
}

/// Starts an installed emulator, detached from Portlight. The name comes from
/// the window: it must be an AVD of this Mac.
pub fn launch(name: &str) -> Result<String, String> {
    let avd = avds().into_iter().find(|a| a.name == name).ok_or(l(
        "Unknown emulator. Refresh the list.",
        "Émulateur inconnu. Actualisez la liste.",
    ))?;
    let emulator = emulator_path().ok_or(l(
        "Android emulator not found. Install it from the Android Studio SDK Manager.",
        "Émulateur Android introuvable. Installez-le depuis le SDK Manager d’Android Studio.",
    ))?;
    let mut child = Command::new(&emulator)
        .args(["-avd", &avd.name])
        .current_dir(home().unwrap_or_else(|| PathBuf::from("/")))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| {
            tr!(
                "Unable to start the emulator: {e}",
                "Impossible de lancer l’émulateur : {e}"
            )
        })?;
    // Reaps the emulator when it exits, so it never stays a zombie.
    thread::spawn(move || {
        let _ = child.wait();
    });
    let display = avd.display_name;
    Ok(tr!("Starting {display}…", "Démarrage de {display}…"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_adb_devices() {
        let text = "List of devices attached\n\
            emulator-5554          device product:sdk_gphone64_arm64 model:sdk_gphone64_arm64 device:emu64a transport_id:1\n\
            28131FDH2002QW         unauthorized usb:1-1 transport_id:3\n\
            R58M12ABCDE            device usb:336592896X product:a52qnsxx model:SM_A525F device:a52q transport_id:2\n\
            192.168.1.20:5555      offline transport_id:4\n\
            0123456789AB           no permissions (missing udev rules? user is in the plugdev group); see [http://developer.android.com/tools/device.html] usb:1-2 transport_id:5\n\n";
        let devices = parse_devices(text);
        assert_eq!(devices.len(), 5);
        assert_eq!(devices[0].state, DeviceState::Ready);
        assert!(!devices[0].usb);
        assert_eq!(devices[1].state, DeviceState::Unauthorized);
        assert!(devices[1].usb);
        assert_eq!(devices[2].model.as_deref(), Some("SM A525F"));
        assert_eq!(devices[3].state, DeviceState::Offline);
        assert_eq!(devices[4].state, DeviceState::NoPermissions);
        assert!(devices[4].usb);
        assert!(parse_devices("* daemon not running; starting now at tcp:5037\n* daemon started successfully\nList of devices attached\n\n").is_empty());
    }

    #[test]
    fn tells_the_transport() {
        assert_eq!(transport_of("emulator-5556", false), Transport::Emulator);
        assert_eq!(transport_of("28131FDH2002QW", true), Transport::Usb);
        assert_eq!(transport_of("192.168.1.20:5555", false), Transport::Wifi);
        assert_eq!(
            transport_of("adb-28131FDH2002QW-AbCdEf._adb-tls-connect._tcp", false),
            Transport::Wifi
        );
    }

    #[test]
    fn parses_props_and_battery() {
        let props = parse_props(
            "[ro.product.model]: [Pixel 7]\n[sys.boot_completed]: [1]\n[ro.build.version.sdk]: [35]\n[empty]: []\n",
        );
        assert_eq!(props["ro.product.model"], "Pixel 7");
        assert_eq!(props["ro.build.version.sdk"], "35");
        assert_eq!(props["empty"], "");
        let battery = "Current Battery Service state:\n  AC powered: false\n  USB powered: true\n  Wireless powered: false\n  status: 2\n  health: 2\n  level: 87\n  scale: 100\n";
        assert_eq!(parse_battery(battery), (Some(87), Some(true)));
        assert_eq!(
            parse_battery("  USB powered: false\n  status: 3\n  level: 40\n"),
            (Some(40), Some(false))
        );
    }

    #[test]
    fn reads_an_avd() {
        let index = parse_ini("avd.ini.encoding=UTF-8\npath=/x/Pixel_8.avd\ntarget=android-35\n");
        let config = parse_ini(
            "avd.ini.displayname=Pixel 8 API 35\nhw.device.name=pixel_8\nabi.type=arm64-v8a\ntag.display=Google Play\n",
        );
        let avd = avd_from("Pixel_8_API_35", &index, &config);
        assert_eq!(avd.display_name, "Pixel 8 API 35");
        assert_eq!(avd.api.as_deref(), Some("35"));
        assert_eq!(avd.device.as_deref(), Some("pixel_8"));
        assert!(!avd.running);
        let bare = avd_from("Medium_Phone", &HashMap::new(), &HashMap::new());
        assert_eq!(bare.display_name, "Medium Phone");
        assert_eq!(bare.api, None);
    }

    const IOREG: &str = r#"+-o USB2.0 Hub@01100000  <class IOUSBHostDevice, id 0x1, registered, matched, active, busy 0 (213 ms), retain 43>
  |   "USB Product Name" = "USB2.0 Hub"
  |   "idVendor" = 7516
  |   "locationID" = 17825792
  +-o AppleUSB20Hub@01100000  <class AppleUSB20Hub, id 0x2, registered, matched, active, busy 0 (206 ms), retain 23>
  | +-o AppleUSB20HubPort@01110000  <class AppleUSB20HubPort, id 0x3, registered, matched, active, busy 0 (17 ms), retain 14>
  | | +-o Pixel 7@01110000  <class IOUSBHostDevice, id 0x4, registered, matched, active, busy 0 (16 ms), retain 24>
  | |   |   "USB Product Name" = "Pixel 7"
  | |   |   "USB Vendor Name" = "Google"
  | |   |   "idVendor" = 6353
  | |   |   "USB Serial Number" = "28131FDH2002QW"
  | |   |   "locationID" = 17891328
  | |   +-o IOUSBHostInterface@0  <class IOUSBHostInterface, id 0x5, registered, matched, active, busy 0 (3 ms), retain 6>
  | |     |   "bInterfaceClass" = 255
  | |     |   "bInterfaceSubClass" = 66
  | |     |   "bInterfaceProtocol" = 1
  | |     +-o Driver  <class SomeDriver, id 0x6, registered, matched, active, busy 0 (0 ms), retain 7>
  | |           "bInterfaceClass" = 3
  | +-o AppleUSB20HubPort@01130000  <class AppleUSB20HubPort, id 0x7, registered, matched, active, busy 0 (189 ms), retain 15>
  | | +-o Portable SSD T7@01130000  <class IOUSBHostDevice, id 0x8, registered, matched, active, busy 0 (51 ms), retain 42>
  | |   |   "USB Product Name" = "PSSD T7"
  | |   |   "idVendor" = 1256
  | |   |   "locationID" = 17956864
  | |   +-o IOUSBHostInterface@0  <class IOUSBHostInterface, id 0x9, registered, matched, active, busy 0 (37 ms), retain 11>
  | |   | |   "bInterfaceClass" = 8
  | |   | |   "bInterfaceSubClass" = 6
  | |   | |   "bInterfaceProtocol" = 80
  +-o IOUSBHostInterface@0  <class IOUSBHostInterface, id 0xa, registered, matched, active, busy 0 (3 ms), retain 6>
  |   "bInterfaceClass" = 9
+-o Galaxy S23@00200000  <class IOUSBHostDevice, id 0xb, registered, matched, active, busy 0 (16 ms), retain 24>
    "USB Product Name" = "SAMSUNG_Android"
    "idVendor" = 1256
    "kUSBSerialNumberString" = "R58M12ABCDE"
    "locationID" = 2097152
  +-o IOUSBHostInterface@0  <class IOUSBHostInterface, id 0xc, registered, matched, active, busy 0 (3 ms), retain 6>
      "bInterfaceClass" = 6
      "bInterfaceSubClass" = 1
      "bInterfaceProtocol" = 1
"#;

    #[test]
    fn parses_usb_devices() {
        let devices = parse_ioreg(IOREG);
        assert_eq!(devices.len(), 4);
        let hub = &devices[0];
        // The hub's interface comes after its children: it is still the hub's.
        assert_eq!(hub.interfaces, vec![(9, 0, 0)]);
        assert!(!hub.is_android());
        let pixel = &devices[1];
        assert_eq!(pixel.vendor, 0x18d1);
        assert_eq!(pixel.serial.as_deref(), Some("28131FDH2002QW"));
        assert_eq!(pixel.interfaces, vec![ADB_INTERFACE]);
        assert!(pixel.is_android());
        // Samsung also makes disks: a mass storage interface is not a phone.
        assert!(!devices[2].is_android());
        let galaxy = &devices[3];
        assert_eq!(galaxy.serial.as_deref(), Some("R58M12ABCDE"));
        assert!(galaxy.is_android());
    }

    #[test]
    fn merges_adb_and_usb() {
        let ready = AndroidDevice {
            serial: "R58M12ABCDE".into(),
            transport: Transport::Usb,
            state: DeviceState::Ready,
            model: Some("SM-A525F".into()),
            manufacturer: None,
            android_version: Some("14".into()),
            sdk: Some(34),
            avd: None,
            port: None,
            battery: None,
            charging: None,
            adb_interface: false,
        };
        let emulator = AndroidDevice {
            serial: "emulator-5554".into(),
            transport: Transport::Emulator,
            avd: Some("Medium_Phone".into()),
            port: Some(5554),
            ..ready.clone()
        };
        let avds = vec![
            avd_from("Medium_Phone", &HashMap::new(), &HashMap::new()),
            avd_from("Pixel_8", &HashMap::new(), &HashMap::new()),
        ];
        let (devices, avds) = merge(vec![ready, emulator], parse_ioreg(IOREG), avds);
        // The Samsung is already listed by ADB; the Pixel is not.
        assert_eq!(devices.len(), 3);
        let unseen = &devices[2];
        assert_eq!(unseen.state, DeviceState::UsbOnly);
        assert_eq!(unseen.serial, "28131FDH2002QW");
        assert_eq!(unseen.model.as_deref(), Some("Pixel 7"));
        assert!(unseen.adb_interface);
        assert!(avds[0].running);
        assert!(!avds[1].running);
    }
}
