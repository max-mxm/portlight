import { Laptop, Monitor, Moon, Search, Sun } from "lucide-react";
import type { Service, ThemePreference, View } from "../types";
import { native } from "../api";
import { isServiceView, views } from "../navigation";
import { LANGUAGES, useT, type Language } from "../i18n";
interface Props {
  view: View;
  project: string;
  projects: string[];
  devServices: Service[];
  oldServices: Service[];
  reviewHours: number;
  theme: ThemePreference;
  navigate: (v: View) => void;
  setPalette: (value: boolean) => void;
  setPaletteQuery: (value: string) => void;
  setView: (value: View) => void;
  setProject: (value: string) => void;
  setQuery: (value: string) => void;
  setTheme: (value: ThemePreference) => void;
  language: Language;
  setLanguage: (value: Language) => void;
  /** Last Android scan, once the Android view has been opened. */
  android: { count: number; attention: number } | null;
}
const themes = [
  { id: "system", icon: Monitor },
  { id: "light", icon: Sun },
  { id: "dark", icon: Moon },
] as const;
// The app icon, drawn on the same grid as the menu bar icon (src-tauri/tray.svg).
function BrandMark() {
  return (
    <svg aria-hidden="true" viewBox="0 0 36 36">
      <g transform="translate(1.5 1.5)">
        <rect className="brand-violet" x="1" y="1" width="31" height="31" />
        <g className="brand-white">
          <path d="M4 5L12 10V13L4 18Z" />
          <path d="M29 5L21 10V13L29 18Z" />
          <rect x="13" y="10" width="7" height="3" />
          <path d="M14 14H19L19.5 23H13.5Z" />
        </g>
        <g className="brand-mint">
          <rect x="14" y="7" width="5" height="2" />
          <rect x="11" y="24" width="11" height="5" />
        </g>
      </g>
    </svg>
  );
}
export function Sidebar({
  view,
  project,
  projects,
  devServices,
  oldServices,
  reviewHours,
  theme,
  navigate,
  setPalette,
  setPaletteQuery,
  setView,
  setProject,
  setQuery,
  setTheme,
  language,
  setLanguage,
  android,
}: Props) {
  const t = useT();
  return (
    <aside className="sidebar">
      {native && <div className="titlebar-space" data-tauri-drag-region />}
      <div className="brand">
        <div className="brand-mark">
          <BrandMark />
        </div>
        <div>
          Portlight<span>{t.sidebar.tagline}</span>
        </div>
      </div>
      <button
        className="command-trigger"
        onClick={() => {
          setPalette(true);
          setPaletteQuery("");
        }}
      >
        <Search aria-hidden="true" size={16} />
        <span>{t.sidebar.quickAction}</span>
        <kbd>⌘ K</kbd>
      </button>
      <div className="nav-label">{t.sidebar.workspace}</div>
      <nav aria-label={t.sidebar.navigation}>
        {views.map(({ id, icon: Icon }) => {
          const active = id === "all" ? isServiceView(view) : view === id;
          return (
            <button
              key={id}
              className={`nav-item ${active ? "active" : ""}`}
              aria-current={active ? "page" : undefined}
              onClick={() => navigate(id)}
            >
              <Icon aria-hidden="true" size={18} />
              <span>{id === "all" ? t.sidebar.services : t.views[id]}</span>
              {id === "all" && oldServices.length > 0 ? (
                <span
                  className="nav-count warning"
                  title={t.overview.reviewHelp(reviewHours)}
                >
                  {oldServices.length}
                </span>
              ) : id === "android" && android ? (
                <span
                  className={`nav-count ${android.attention ? "warning" : ""}`}
                >
                  {android.count}
                </span>
              ) : null}
            </button>
          );
        })}
      </nav>
      <div className="nav-label project-label">
        {t.sidebar.projects} <span>{projects.length}</span>
      </div>
      <div className="project-nav">
        {projects.length ? (
          projects.map((p, i) => (
            <button
              key={p}
              className={`project-item ${project === p ? "selected" : ""}`}
              onClick={() => {
                setView("all");
                setProject(project === p ? "" : p);
                setQuery("");
              }}
            >
              <span className={`project-dot color-${i % 4}`} />
              <span>{p}</span>
              <span className="project-count">
                {devServices.filter((s) => s.project === p).length}
              </span>
            </button>
          ))
        ) : (
          <p className="sidebar-empty">{t.sidebar.projectsEmpty}</p>
        )}
      </div>
      <div className="sidebar-bottom">
        <div className="local-machine">
          <Laptop aria-hidden="true" size={19} />
          <div>
            {t.common.thisMac}
            <span>{t.sidebar.machineNote}</span>
          </div>
          <span className="dot green" />
        </div>
        <div className="sidebar-switches">
          <div
            className="theme-switch language-switch"
            role="group"
            aria-label={t.settings.language}
          >
            {LANGUAGES.map(({ id, name }) => (
              <button
                key={id}
                lang={id}
                aria-pressed={language === id}
                title={name}
                onClick={() => setLanguage(id)}
              >
                <span>{id.toUpperCase()}</span>
              </button>
            ))}
          </div>
          <div
            className="theme-switch"
            role="group"
            aria-label={t.sidebar.theme}
          >
            {themes.map(({ id, icon: Icon }) => (
              <button
                key={id}
                aria-pressed={theme === id}
                title={
                  id === "system"
                    ? t.sidebar.themeSystemTitle
                    : t.sidebar.themeTitle(t.sidebar.themes[id])
                }
                onClick={() => setTheme(id)}
              >
                <Icon aria-hidden="true" size={15} />
                <span className="sr-only">{t.sidebar.themes[id]}</span>
              </button>
            ))}
          </div>
        </div>
      </div>
    </aside>
  );
}
