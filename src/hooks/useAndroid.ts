import { useCallback, useEffect, useRef, useState } from "react";
import * as api from "../api";
import type { AndroidSnapshot } from "../types";

const REFRESH_MS = 3000;

/** Android devices, polled only while the Android view is visible: listing
 *  devices starts the ADB server, so Portlight does not do it unasked. */
export function useAndroid({
  active,
  paused,
}: {
  active: boolean;
  paused: boolean;
}) {
  const [snapshot, setSnapshot] = useState<AndroidSnapshot | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");
  const scanning = useRef(false);
  const refresh = useCallback(async () => {
    if (!api.native || scanning.current) return;
    scanning.current = true;
    setLoading(true);
    try {
      setSnapshot(await api.scanAndroid());
      setError("");
    } catch (e) {
      setError(String(e));
    } finally {
      scanning.current = false;
      setLoading(false);
    }
  }, []);
  useEffect(() => {
    if (!active) return;
    const run = () => {
      if (!paused && document.visibilityState === "visible") void refresh();
    };
    run();
    const timer = setInterval(run, REFRESH_MS);
    document.addEventListener("visibilitychange", run);
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", run);
    };
  }, [active, paused, refresh]);
  return { snapshot, loading, error, refresh };
}
