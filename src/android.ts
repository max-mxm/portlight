import type {
  AndroidDevice,
  AndroidSnapshot,
  AndroidState,
  Avd,
} from "./types";

/** Colour of the identity square: green ready, yellow needs the user,
 *  outlined while starting, grey for special modes and stopped emulators. */
export type AndroidTone = "ready" | "attention" | "starting" | "idle";

/** An emulator listed as offline is still booting. */
export function effectiveState(device: AndroidDevice): AndroidState {
  return device.transport === "emulator" && device.state === "offline"
    ? "booting"
    : device.state;
}

export function tone(device: AndroidDevice): AndroidTone {
  switch (effectiveState(device)) {
    case "ready":
      return "ready";
    case "booting":
      return "starting";
    case "unauthorized":
    case "offline":
    case "noPermissions":
    case "usbOnly":
    case "unknown":
      return "attention";
    default:
      return "idle";
  }
}

export const needsAttention = (device: AndroidDevice) =>
  tone(device) === "attention";

const rank: Record<AndroidTone, number> = {
  attention: 0,
  starting: 1,
  ready: 2,
  idle: 3,
};

/** Physical devices first by what needs the user, then by name. */
function byState(a: AndroidDevice, b: AndroidDevice) {
  return (
    rank[tone(a)] - rank[tone(b)] ||
    (a.model ?? a.serial).localeCompare(b.model ?? b.serial)
  );
}

export interface AndroidGroups {
  phones: AndroidDevice[];
  /** Running emulators, with their AVD when it is installed here. */
  running: { device: AndroidDevice; avd: Avd | null }[];
  /** Installed emulators that are not running. */
  stopped: Avd[];
  attention: number;
}

export function androidGroups(snapshot: AndroidSnapshot | null): AndroidGroups {
  const devices = snapshot?.devices ?? [];
  const avds = snapshot?.avds ?? [];
  const phones = devices
    .filter((d) => d.transport !== "emulator")
    .sort(byState);
  const running = devices
    .filter((d) => d.transport === "emulator")
    .sort((a, b) => (a.port ?? 0) - (b.port ?? 0))
    .map((device) => ({
      device,
      avd: avds.find((a) => a.name === device.avd) ?? null,
    }));
  return {
    phones,
    running,
    stopped: avds.filter((a) => !a.running),
    attention: devices.filter(needsAttention).length,
  };
}

/** "Android 15 · API 35" or what is known of it. */
export function androidVersion(
  version: string | null,
  sdk: number | string | null,
) {
  return [version && `Android ${version}`, sdk && `API ${sdk}`]
    .filter(Boolean)
    .join(" · ");
}
