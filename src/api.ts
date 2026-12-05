import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type {
  ActivitySnapshot,
  AndroidSnapshot,
  Settings,
  Snapshot,
  StopResult,
  StopScope,
  ThemePreference,
} from "./types";
export const native = isTauri();
export const scan = () => invoke<Snapshot>("scan_services");
export const stop = (id: string, force = false, scope: StopScope = "service") =>
  invoke<StopResult>("stop_service", { id, force, scope });
/** Stops a project group: processes with their launcher, containers with their Compose project. */
export const stopServices = (ids: string[], force = false) =>
  invoke<StopResult>("stop_services", { ids, force });
/** CPU and memory of the Mac and of each process, grouped by application. */
export const sampleActivity = () => invoke<ActivitySnapshot>("sample_activity");
/** Quits applications (like ⌘Q) and stops processes from the Processes view. */
export const stopActivity = (ids: string[], force = false) =>
  invoke<StopResult>("stop_activity", { ids, force });
/** Phones and emulators seen by ADB, installed emulators, USB phones ADB does not see. */
export const scanAndroid = () => invoke<AndroidSnapshot>("scan_android");
/** Starts an installed emulator (AVD) by name. */
export const launchEmulator = (name: string) =>
  invoke<string>("launch_emulator", { name });
export const openPort = (id: string, port: number) =>
  invoke<void>("open_port", { id, port });
export const openFolder = (id: string, editor: string | null = null) =>
  invoke<string>("open_folder", { id, editor });
export const listEditors = () => invoke<string[]>("list_editors");
export const getSettings = () => invoke<Settings>("get_settings");
export const saveSettings = (settings: Settings) =>
  invoke<Settings>("save_settings", { settings });
export const getAutostart = () => invoke<boolean>("get_autostart");
export const setAutostart = (enabled: boolean) =>
  invoke<boolean>("set_autostart", { enabled });
/** Snapshots taken by the backend (menu bar refresh). */
export const onSnapshot = (handler: (snapshot: Snapshot) => void) =>
  listen<Snapshot>("portlight://snapshot", (e) => handler(e.payload));
/** A figure chosen in the menu bar: the window shows the matching view. */
export const onNavigate = (handler: (view: string) => void) =>
  listen<string>("portlight://navigate", (e) => handler(e.payload));
/** Title bar and window background follow the theme chosen in Portlight. */
export const applyWindowTheme = async (
  preference: ThemePreference,
  background: string,
) => {
  const window = getCurrentWindow();
  await window.setTheme(preference === "system" ? null : preference);
  await window.setBackgroundColor(background);
};
