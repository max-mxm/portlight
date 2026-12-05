import { describe, expect, it } from "vitest";
import { androidGroups, androidVersion, effectiveState, tone } from "./android";
import { androidDevice, androidSnapshot } from "./test/android";

describe("Android", () => {
  it("colours each state: ready, needs the user, starting, idle", () => {
    expect(tone(androidDevice({ state: "ready" }))).toBe("ready");
    expect(tone(androidDevice({ state: "unauthorized" }))).toBe("attention");
    expect(tone(androidDevice({ state: "usbOnly" }))).toBe("attention");
    expect(tone(androidDevice({ state: "booting" }))).toBe("starting");
    expect(tone(androidDevice({ state: "bootloader" }))).toBe("idle");
  });

  it("treats an offline emulator as starting", () => {
    const emulator = androidDevice({
      serial: "emulator-5554",
      transport: "emulator",
      state: "offline",
    });
    expect(effectiveState(emulator)).toBe("booting");
    expect(tone(androidDevice({ state: "offline" }))).toBe("attention");
  });

  it("puts what needs the user first and splits emulators", () => {
    const groups = androidGroups(androidSnapshot());
    // Both need the user, then by name ("moto g" before the bare serial).
    expect(groups.phones.map((d) => d.state)).toEqual([
      "usbOnly",
      "unauthorized",
      "ready",
    ]);
    expect(groups.running).toHaveLength(1);
    expect(groups.running[0].avd?.displayName).toBe("Medium Phone");
    expect(groups.stopped.map((a) => a.name)).toEqual(["Pixel_8_API_35"]);
    expect(groups.attention).toBe(2);
    expect(androidGroups(null).phones).toEqual([]);
  });

  it("writes the Android version", () => {
    expect(androidVersion("15", 35)).toBe("Android 15 · API 35");
    expect(androidVersion(null, "37.2")).toBe("API 37.2");
    expect(androidVersion(null, null)).toBe("");
  });
});
