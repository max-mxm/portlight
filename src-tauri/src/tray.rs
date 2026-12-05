//! Menu bar: the health of the Mac next to the icon, every figure in the menu.
use crate::{
    i18n::l,
    vitals::{self, Vitals},
};
use std::sync::Mutex;
use tauri::{
    menu::{Menu, MenuBuilder, MenuEvent, MenuItem},
    tray::TrayIconBuilder,
    AppHandle, Emitter, Manager, Wry,
};

const TRAY: &str = "portlight";
/// Asks the window to show a view ("processes").
pub const NAVIGATE: &str = "portlight://navigate";
const HEALTH: &str = "health";

/// Last sample, and the menu lines that update in place.
#[derive(Default)]
pub struct TrayState {
    vitals: Mutex<Option<Vitals>>,
    items: Mutex<Vec<(String, MenuItem<Wry>)>>,
}

fn health(vitals: &Vitals) -> String {
    let alerts = vitals::alerts(vitals);
    if alerts.is_empty() {
        l("✓ Nothing to report", "✓ Rien à signaler").to_string()
    } else {
        let text: Vec<String> = alerts.iter().map(vitals::alert_text).collect();
        format!("⚠︎ {}", text.join(" · "))
    }
}

/// Health line and figures, with their menu ids.
fn vital_lines(vitals: Option<&Vitals>) -> Vec<(String, String)> {
    match vitals {
        None => vec![(
            HEALTH.to_string(),
            l("Measuring the Mac…", "Mesure du Mac…").to_string(),
        )],
        Some(v) => std::iter::once((HEALTH.to_string(), health(v)))
            .chain(
                vitals::lines(v)
                    .into_iter()
                    .map(|(id, text)| (format!("vital:{id}"), text)),
            )
            .collect(),
    }
}

fn menu(app: &AppHandle, vitals: Option<&Vitals>) -> tauri::Result<Menu<Wry>> {
    let mut builder = MenuBuilder::new(app);
    let lines = vital_lines(vitals);
    for (id, text) in &lines {
        builder = builder.text(id, text);
    }
    let menu = builder
        .separator()
        .text("open", l("Open Portlight", "Ouvrir Portlight"))
        .separator()
        .text("quit", l("Quit Portlight", "Quitter Portlight"))
        .build()?;
    let items = lines
        .iter()
        .filter_map(|(id, _)| {
            let item = menu.get(id.as_str())?.as_menuitem()?.clone();
            Some((id.clone(), item))
        })
        .collect();
    if let Ok(mut current) = app.state::<TrayState>().items.lock() {
        *current = items;
    }
    Ok(menu)
}

pub fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn on_menu(app: &AppHandle, event: MenuEvent) {
    match event.id().as_ref() {
        "open" => show_window(app),
        "quit" => app.exit(0),
        // The figures open the Processes view, which details them.
        id if id == HEALTH || id.starts_with("vital:") => {
            show_window(app);
            let _ = app.emit(NAVIGATE, "processes");
        }
        _ => {}
    }
}

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    TrayIconBuilder::with_id(TRAY)
        .icon(tauri::include_image!("icons/tray.png"))
        .icon_as_template(true)
        .tooltip("Portlight")
        .menu(&menu(app, None)?)
        .show_menu_on_left_click(true)
        .on_menu_event(on_menu)
        .build(app)?;
    Ok(())
}

fn set_title(app: &AppHandle, state: &TrayState) {
    let Some(tray) = app.tray_by_id(TRAY) else {
        return;
    };
    let title = state
        .vitals
        .lock()
        .ok()
        .and_then(|v| {
            v.as_ref()
                .map(|v| vitals::title(v, &vitals::title_metrics()))
        })
        .unwrap_or_default();
    let _ = tray.set_title((!title.is_empty()).then_some(title));
}

fn rebuild(app: &AppHandle, state: &TrayState) {
    let Some(tray) = app.tray_by_id(TRAY) else {
        return;
    };
    let vitals = state.vitals.lock().ok().and_then(|v| v.clone());
    if let Ok(menu) = menu(app, vitals.as_ref()) {
        let _ = tray.set_menu(Some(menu));
    }
}

/// New sample: the figures change in place, even in the open menu.
pub fn tick(app: &AppHandle, sample: Vitals) {
    let state = app.state::<TrayState>();
    let lines = vital_lines(Some(&sample));
    if let Ok(mut current) = state.vitals.lock() {
        *current = Some(sample);
    }
    let same = state.items.lock().is_ok_and(|items| {
        items.len() == lines.len() && items.iter().zip(&lines).all(|((a, _), (b, _))| a == b)
    });
    if same {
        if let Ok(items) = state.items.lock() {
            for ((_, item), (_, text)) in items.iter().zip(&lines) {
                let _ = item.set_text(text);
            }
        }
    } else {
        // A figure appeared or went away (first sample, battery…).
        rebuild(app, &state);
    }
    set_title(app, &state);
}

/// Settings saved: the chosen figures and the language apply at once.
pub fn refresh(app: &AppHandle) {
    let state = app.state::<TrayState>();
    rebuild(app, &state);
    set_title(app, &state);
}
