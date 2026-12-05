import type { AndroidDevice, AndroidSnapshot, Avd } from "../types";

export const androidDevice = (
  overrides: Partial<AndroidDevice> = {},
): AndroidDevice => ({
  serial: "28131FDH2002QW",
  transport: "usb",
  state: "ready",
  model: "Pixel 7",
  manufacturer: "Google",
  androidVersion: "15",
  sdk: 35,
  avd: null,
  port: null,
  battery: 87,
  charging: true,
  adbInterface: false,
  ...overrides,
});

export const avd = (overrides: Partial<Avd> = {}): Avd => ({
  name: "Medium_Phone",
  displayName: "Medium Phone",
  api: "37.2",
  device: "medium_phone",
  abi: "arm64-v8a",
  tag: "Google APIs",
  running: false,
  ...overrides,
});

export const androidSnapshot = (
  overrides: Partial<AndroidSnapshot> = {},
): AndroidSnapshot => ({
  adbPath: "/Users/me/Library/Android/sdk/platform-tools/adb",
  emulatorPath: "/Users/me/Library/Android/sdk/emulator/emulator",
  devices: [
    androidDevice(),
    androidDevice({
      serial: "R58M12ABCDE",
      state: "unauthorized",
      model: null,
      manufacturer: null,
      androidVersion: null,
      sdk: null,
      battery: null,
      charging: null,
    }),
    androidDevice({
      serial: "ZY22ABC",
      state: "usbOnly",
      model: "moto g",
      manufacturer: "Motorola",
      androidVersion: null,
      sdk: null,
      battery: null,
      charging: null,
    }),
    androidDevice({
      serial: "emulator-5554",
      transport: "emulator",
      model: "sdk_gphone64_arm64",
      avd: "Medium_Phone",
      port: 5554,
      battery: null,
      charging: null,
    }),
  ],
  avds: [
    avd({ running: true }),
    avd({ name: "Pixel_8_API_35", displayName: "Pixel 8 API 35", api: "35" }),
  ],
  warnings: [],
  scannedAt: 1_700_000_000_000,
  ...overrides,
});
