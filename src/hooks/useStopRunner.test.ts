// @vitest-environment jsdom
import { describe, expect, it, vi } from "vitest";
import { act, renderHook } from "@testing-library/react";
import { useStopRunner } from "./useStopRunner";

const outcome = (stopped: boolean) => ({
  stopped,
  message: stopped ? "Stopped." : "Still running.",
  remainingPorts: [],
});

describe("Arrêts de la fenêtre", () => {
  it("retient ce qui résiste, puis l’oublie après un arrêt réussi", async () => {
    const setToast = vi.fn();
    const record = vi.fn();
    const { result } = renderHook(() => useStopRunner({ setToast, record }));
    const run = (stopped: boolean) =>
      act(() =>
        result.current.run({
          marks: ["web"],
          keys: ["group:web"],
          call: async () => outcome(stopped),
          entry: { name: "web", ports: [3000] },
        }),
      );
    await run(false);
    expect(result.current.resistant.has("group:web")).toBe(true);
    expect(result.current.stopping).toBeNull();
    expect(record).toHaveBeenCalledWith({
      name: "web",
      ports: [3000],
      message: "Still running.",
      success: false,
    });
    await run(true);
    expect(result.current.resistant.size).toBe(0);
    expect(setToast).toHaveBeenLastCalledWith("Stopped.");
  });
  it("affiche l’erreur sans rien écrire dans l’historique", async () => {
    const setToast = vi.fn();
    const record = vi.fn();
    const { result } = renderHook(() => useStopRunner({ setToast, record }));
    let value: unknown;
    await act(async () => {
      value = await result.current.run({
        marks: ["web"],
        keys: ["service:web"],
        call: () => Promise.reject("A stop is already in progress."),
        entry: { name: "web", ports: [] },
      });
    });
    expect(value).toBeNull();
    expect(setToast).toHaveBeenCalledWith("A stop is already in progress.");
    expect(record).not.toHaveBeenCalled();
    expect(result.current.stopping).toBeNull();
  });
});
