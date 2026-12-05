use crate::i18n::l;
mod actions;
mod android;
mod docker;
mod gate;
mod i18n;
mod lineage;
mod model;
mod monitor;
mod policy;
mod process;
mod project;
mod scan;
mod sensors;
mod settings;
mod tray;
mod vitals;
use actions::Scope;
use gate::{lock, StopGate, StopKey};
use model::{Service, Snapshot, StopResult};
use settings::Settings;
use std::{sync::Mutex, time::Duration};
use tauri::{window::Color, AppHandle, Emitter, Manager, RunEvent, Theme, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};

const SNAPSHOT_EVENT: &str = "portlight://snapshot";
/// Health figures of the menu bar.
const VITALS_REFRESH: Duration = Duration::from_secs(3);

/// Previous counters and last sample of the Processes view.
#[derive(Default)]
struct Activity {
    counters: Mutex<Option<monitor::Counters>>,
    last: Mutex<Option<monitor::ActivitySnapshot>>,
}

#[derive(Default)]
struct Inventory {
    snapshot: Mutex<Option<Snapshot>>,
}

impl Inventory {
    fn store(&self, snapshot: &Snapshot) {
        *lock(&self.snapshot) = Some(snapshot.clone());
    }

    /// The services of the last scan, read once: a stop and its inventory
    /// always come from the same snapshot.
    fn services(&self) -> Vec<Service> {
        lock(&self.snapshot)
            .as_ref()
            .map(|s| s.services.clone())
            .unwrap_or_default()
    }
}

fn find(services: &[Service], id: &str) -> Result<Service, String> {
    services
        .iter()
        .find(|s| s.id == id)
        .cloned()
        .ok_or_else(|| {
            l(
                "Unknown service. Refresh the list.",
                "Service inconnu. Actualisez la liste.",
            )
            .into()
        })
}

/// Scans outside the UI thread, then sends the result to the window.
pub fn refresh_in_background(app: AppHandle) {
    std::thread::spawn(move || {
        if let Ok(snapshot) = scan::snapshot() {
            app.state::<Inventory>().store(&snapshot);
            let _ = app.emit(SNAPSHOT_EVENT, &snapshot);
        }
    });
}

/// Samples the health of the Mac for the menu bar, without any process.
fn start_vitals(app: AppHandle) {
    std::thread::spawn(move || {
        let mut sampler = vitals::Sampler::default();
        // The first CPU and network figures need a second reading.
        sampler.sample();
        std::thread::sleep(Duration::from_secs(1));
        loop {
            tray::tick(&app, sampler.sample());
            std::thread::sleep(VITALS_REFRESH);
        }
    });
}

#[tauri::command]
async fn scan_services(app: AppHandle) -> Result<Snapshot, String> {
    let snapshot = tauri::async_runtime::spawn_blocking(scan::snapshot)
        .await
        .map_err(|e| e.to_string())??;
    app.state::<Inventory>().store(&snapshot);
    Ok(snapshot)
}

#[tauri::command]
async fn stop_service(
    id: String,
    force: bool,
    scope: String,
    state: tauri::State<'_, Inventory>,
    gate: tauri::State<'_, StopGate>,
) -> Result<StopResult, String> {
    let scope = Scope::parse(&scope)?;
    let inventory = state.services();
    let service = find(&inventory, &id)?;
    let key = StopKey::Service(scope, id);
    gate.run(vec![key.clone()], force, move || {
        let result = actions::stop(service, &inventory, force, scope)?;
        let resisting = if result.stopped { vec![] } else { vec![key] };
        Ok((result, resisting))
    })
    .await
}

/// Stops the services of a project group shown in the window.
#[tauri::command]
async fn stop_services(
    ids: Vec<String>,
    force: bool,
    state: tauri::State<'_, Inventory>,
    gate: tauri::State<'_, StopGate>,
) -> Result<StopResult, String> {
    let inventory = state.services();
    let services = ids
        .iter()
        .map(|id| find(&inventory, id))
        .collect::<Result<Vec<_>, _>>()?;
    if services.is_empty() {
        return Err(l("No service to stop", "Aucun service à arrêter").into());
    }
    // Processes only: containers are never forced.
    let keys = services
        .iter()
        .filter(|s| s.container_id.is_none())
        .map(|s| StopKey::group(&s.id))
        .collect();
    gate.run(keys, force, move || {
        let stop = actions::stop_many(&services, &inventory, force)?;
        let resisting = stop.resisting.iter().map(|id| StopKey::group(id)).collect();
        Ok((stop.result, resisting))
    })
    .await
}

/// Samples CPU and memory, per process and for the whole Mac.
#[tauri::command]
async fn sample_activity(
    state: tauri::State<'_, Activity>,
) -> Result<monitor::ActivitySnapshot, String> {
    let previous = lock(&state.counters).take();
    let (snapshot, counters) =
        tauri::async_runtime::spawn_blocking(move || monitor::sample(previous))
            .await
            .map_err(|e| e.to_string())??;
    *lock(&state.counters) = Some(counters);
    *lock(&state.last) = Some(snapshot.clone());
    Ok(snapshot)
}

/// Quits applications and stops processes chosen in the Processes view.
#[tauri::command]
async fn stop_activity(
    ids: Vec<String>,
    force: bool,
    activity: tauri::State<'_, Activity>,
    gate: tauri::State<'_, StopGate>,
) -> Result<StopResult, String> {
    if ids.is_empty() {
        return Err(l("No process to stop", "Aucun processus à arrêter").into());
    }
    let targets = {
        let last = lock(&activity.last);
        let snapshot = last.as_ref().ok_or(l(
            "No sample yet. Refresh the list.",
            "Aucun relevé pour l’instant. Actualisez la liste.",
        ))?;
        ids.iter()
            .map(|id| monitor::resolve(snapshot, id).map(|t| (id.clone(), t)))
            .collect::<Result<Vec<_>, _>>()?
    };
    let keys = ids.into_iter().map(StopKey::Activity).collect();
    gate.run(keys, force, move || {
        let stop = actions::stop_activity(targets, force)?;
        Ok((
            stop.result,
            stop.resisting.into_iter().map(StopKey::Activity).collect(),
        ))
    })
    .await
}

#[tauri::command]
async fn open_port(
    id: String,
    port: u16,
    state: tauri::State<'_, Inventory>,
) -> Result<(), String> {
    if !find(&state.services(), &id)?.ports.contains(&port) {
        return Err(l("Port not in the inventory", "Port absent de l’inventaire").into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        process::output(
            "/usr/bin/open",
            &[&format!("http://localhost:{port}")],
            Duration::from_secs(3),
        )
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(())
}

#[tauri::command]
async fn open_folder(
    id: String,
    editor: Option<String>,
    state: tauri::State<'_, Inventory>,
) -> Result<String, String> {
    let service = find(&state.services(), &id)?;
    tauri::async_runtime::spawn_blocking(move || actions::open_folder(&service, editor.as_deref()))
        .await
        .map_err(|e| e.to_string())?
}

/// Phones and emulators seen by ADB, installed emulators, USB phones ADB does not see.
#[tauri::command]
async fn scan_android() -> Result<android::AndroidSnapshot, String> {
    tauri::async_runtime::spawn_blocking(android::snapshot)
        .await
        .map_err(|e| e.to_string())
}

/// Starts an installed emulator; the backend checks the name against the AVD list.
#[tauri::command]
async fn launch_emulator(name: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || android::launch(&name))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn list_editors() -> Vec<String> {
    actions::editors()
}

#[tauri::command]
fn get_settings() -> Settings {
    settings::load()
}

#[tauri::command]
fn save_settings(app: AppHandle, settings: Settings) -> Result<Settings, String> {
    let saved = settings::save(settings)?;
    tray::refresh(&app);
    Ok(saved)
}

#[tauri::command]
fn get_autostart(app: AppHandle) -> Result<bool, String> {
    app.autolaunch().is_enabled().map_err(|e| e.to_string())
}

#[tauri::command]
fn set_autostart(app: AppHandle, enabled: bool) -> Result<bool, String> {
    let launcher = app.autolaunch();
    if enabled {
        launcher.enable()
    } else {
        launcher.disable()
    }
    .map_err(|e| e.to_string())?;
    launcher.is_enabled().map_err(|e| e.to_string())
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec!["--hidden"]),
        ))
        .manage(Inventory::default())
        .manage(StopGate::default())
        .manage(Activity::default())
        .manage(tray::TrayState::default())
        .invoke_handler(tauri::generate_handler![
            scan_services,
            stop_service,
            stop_services,
            sample_activity,
            stop_activity,
            open_port,
            open_folder,
            scan_android,
            launch_emulator,
            list_editors,
            get_settings,
            save_settings,
            get_autostart,
            set_autostart
        ])
        .setup(|app| {
            // Applies the saved language before the menu bar is built.
            settings::load();
            tray::create(app.handle())?;
            // Matches macOS until the page applies the chosen theme (--bg in styles.css).
            if let Some(window) = app.get_webview_window("main") {
                let dark = window.theme().is_ok_and(|t| t == Theme::Dark);
                let _ = window.set_background_color(Some(if dark {
                    Color(0x12, 0x13, 0x23, 0xff)
                } else {
                    Color(0xf6, 0xf5, 0xf0, 0xff)
                }));
            }
            // Launched at login: stay in the menu bar until asked.
            if !std::env::args().any(|arg| arg == "--hidden") {
                tray::show_window(app.handle());
            }
            refresh_in_background(app.handle().clone());
            start_vitals(app.handle().clone());
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the window keeps Portlight available in the menu bar.
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .build(tauri::generate_context!())
        .expect("Unable to start Portlight")
        .run(|app, event| {
            if let RunEvent::Reopen { .. } = event {
                tray::show_window(app);
            }
        });
}

pub fn print_snapshot() -> Result<(), String> {
    println!(
        "{}",
        serde_json::to_string_pretty(&scan::snapshot()?).map_err(|e| e.to_string())?
    );
    Ok(())
}

pub fn print_android() {
    println!(
        "{}",
        serde_json::to_string_pretty(&android::snapshot()).unwrap_or_default()
    );
}

/// Menu bar title and menu lines, as Portlight would show them now.
pub fn print_vitals() {
    let settings = settings::load();
    let mut sampler = vitals::Sampler::default();
    sampler.sample();
    std::thread::sleep(Duration::from_secs(1));
    let sample = sampler.sample();
    println!("{}", vitals::title(&sample, &settings.tray_metrics));
    for alert in vitals::alerts(&sample) {
        println!("⚠︎ {}", vitals::alert_text(&alert));
    }
    for (_, line) in vitals::lines(&sample) {
        println!("{line}");
    }
}
