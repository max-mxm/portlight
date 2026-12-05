import {
  Cpu,
  History,
  Layers3,
  Settings2,
  ShieldCheck,
  Smartphone,
} from "lucide-react";
import type { Messages } from "./i18n";
import type { View } from "./types";
/** The service list and its filters (chips above the list). */
export const serviceViews: readonly View[] = [
  "all",
  "process",
  "docker",
  "old",
];
export const isServiceView = (view: View) => serviceViews.includes(view);
/** Sidebar entries: "all" stands for the whole service list. */
export const views = [
  { id: "all", icon: Layers3 },
  { id: "system", icon: ShieldCheck },
  { id: "processes", icon: Cpu },
  { id: "android", icon: Smartphone },
  { id: "history", icon: History },
  { id: "settings", icon: Settings2 },
] as const;
export function heading(view: View, reviewHours: number, t: Messages) {
  const { title, description } = t.headings[view];
  return {
    title,
    description:
      typeof description === "function"
        ? description(reviewHours)
        : description,
  };
}
