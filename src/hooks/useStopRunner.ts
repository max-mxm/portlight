import { useCallback, useState } from "react";
import type { Activity, StopResult } from "../types";

export interface StopRun {
  /** Shown as "Stopping…" while the stop runs: rows or a group. */
  marks: string[];
  /** Kept when a normal stop leaves them running, to offer a force stop. */
  keys: string[];
  call: () => Promise<StopResult>;
  /** History entry, completed with the outcome. */
  entry: { name: string; ports: number[] };
}

/** One stop at a time for the whole window, from any view: runs it, says the
 *  outcome, writes the history and remembers what resisted. */
export function useStopRunner({
  setToast,
  record,
}: {
  setToast: (message: string) => void;
  record: (entry: Omit<Activity, "id" | "at">) => void;
}) {
  const [stopping, setStopping] = useState<string[] | null>(null);
  const [resistant, setResistant] = useState<Set<string>>(new Set());
  const run = useCallback(
    async ({ marks, keys, call, entry }: StopRun) => {
      setStopping(marks);
      try {
        const result = await call();
        setToast(result.message);
        record({ ...entry, message: result.message, success: result.stopped });
        setResistant((current) => {
          const next = new Set(current);
          for (const key of keys)
            if (result.stopped) next.delete(key);
            else next.add(key);
          return next;
        });
        return result;
      } catch (e) {
        setToast(String(e));
        return null;
      } finally {
        setStopping(null);
      }
    },
    [setToast, record],
  );
  return { stopping, resistant, run };
}
