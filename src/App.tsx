import { useEffect, useMemo, useRef, useState } from "react";
import {
  Activity as ActivityIcon,
  ListCollapse,
  Pause,
  Play,
  RefreshCw,
  TriangleAlert,
  X,
} from "lucide-react";
import * as api from "./api";
import type { Service, Settings, StopRequest, View } from "./types";
import { groupServices, isOld, stopPlan, visibleServices } from "./services";
import { heading } from "./navigation";
import { useInventory } from "./hooks/useInventory";
import { useAndroid } from "./hooks/useAndroid";
import { useHistory } from "./hooks/useHistory";
import { useShortcuts } from "./hooks/useShortcuts";
import { useTheme } from "./hooks/useTheme";
import { useSettings } from "./hooks/useSettings";
import { useStopRunner } from "./hooks/useStopRunner";
import { Sidebar } from "./components/Sidebar";
import { ViewChips } from "./components/ViewChips";
import { ServicesPanel } from "./components/ServicesPanel";
import { ProcessesPanel } from "./components/ProcessesPanel";
import { AndroidPanel } from "./components/AndroidPanel";
import { needsAttention } from "./android";
import { ActivityPanel } from "./components/ActivityPanel";
import { ServiceDetails } from "./components/ServiceDetails";
import { StopConfirmation } from "./components/StopConfirmation";
import { CommandPalette } from "./components/CommandPalette";
import { SettingsPanel } from "./components/SettingsPanel";
import { I18nProvider, messages, type Language } from "./i18n";

export default function App() {
  const [view, setView] = useState<View>("all");
  const [query, setQuery] = useState("");
  const [project, setProject] = useState("");
  const [paused, setPaused] = useState(false);
  const [details, setDetails] = useState<Service | null>(null);
  const [confirm, setConfirm] = useState<StopRequest | null>(null);
  const [palette, setPalette] = useState(false);
  const [paletteQuery, setPaletteQuery] = useState("");
  const [toast, setToast] = useState("");
  const [sort, setSort] = useState<"project" | "age">("project");
  const searchRef = useRef<HTMLInputElement>(null);
  const { activity, record, clear } = useHistory();
  const runner = useStopRunner({ setToast, record });
  const { stopping: busy, resistant } = runner;
  const { snapshot, loading, error, refresh, now } = useInventory({
    paused,
    busy: busy !== null,
  });
  const android = useAndroid({ active: view === "android", paused });
  const { preference: theme, setPreference: setTheme } = useTheme();
  const { settings, save: saveSettings } = useSettings();
  const { reviewHours } = settings;
  const t = messages[settings.language] ?? messages.en;
  useEffect(() => {
    document.documentElement.lang = settings.language;
  }, [settings.language]);
  async function setLanguage(language: Language) {
    try {
      await saveSettings({ ...settings, language });
      // Protection reasons and warnings come from the backend.
      void refresh();
    } catch (e) {
      setToast(String(e));
    }
  }
  const simple = settings.simpleView;
  async function setTrayMetrics(trayMetrics: Settings["trayMetrics"]) {
    try {
      await saveSettings({ ...settings, trayMetrics });
    } catch (e) {
      setToast(String(e));
    }
  }
  async function setSimple(simpleView: boolean) {
    try {
      await saveSettings({ ...settings, simpleView });
    } catch (e) {
      setToast(String(e));
    }
  }
  const services = useMemo(() => snapshot?.services ?? [], [snapshot]);
  const devServices = services.filter(
    (s) => s.kind === "process" || s.kind === "docker",
  );
  const oldServices = services.filter((s) => isOld(s, reviewHours));
  const projects = [...new Set(devServices.map((s) => s.project))].sort();
  useShortcuts({
    palette: () => {
      setPalette((p) => !p);
      setPaletteQuery("");
    },
    refresh: () => void refresh(),
    search: () => searchRef.current?.focus(),
  });
  useEffect(() => {
    if (!toast) return;
    const t = setTimeout(() => setToast(""), 6500);
    return () => clearTimeout(t);
  }, [toast]);
  // A figure of the menu bar: show the view that details it.
  useEffect(() => {
    if (!api.native) return;
    const unlisten = api.onNavigate((next) => {
      if (next === "processes") {
        setView("processes");
        setProject("");
        setQuery("");
      }
    });
    return () => void unlisten.then((stop) => stop());
  }, []);
  const groups = useMemo(() => {
    const visible = visibleServices(
      services,
      view,
      query,
      project,
      reviewHours,
    );
    return { visible, entries: groupServices(visible, sort, t.page.byAge) };
  }, [services, view, query, project, reviewHours, sort, t]);
  function navigate(next: View) {
    setView(next);
    setProject("");
    setQuery("");
  }
  async function open(s: Service, port: number) {
    try {
      await api.openPort(s.id, port);
    } catch (e) {
      setToast(String(e));
    }
  }
  async function openFolder(s: Service, editor: string | null) {
    try {
      await api.openFolder(s.id, editor);
    } catch (e) {
      setToast(String(e));
    }
  }
  async function copy(text: string): Promise<boolean> {
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch {
      return false;
    }
  }

  async function stop(request: StopRequest) {
    setConfirm(null);
    const plan = stopPlan(request, services, t);
    const result = await runner.run({
      marks: [plan.mark],
      keys: [plan.key],
      call: () =>
        request.scope === "project"
          ? api.stopServices(
              request.members.map((m) => m.id),
              request.force,
            )
          : api.stop(request.service.id, request.force, request.scope),
      entry: { name: plan.historyName, ports: plan.freed },
    });
    if (!result) return;
    if (result.stopped) setDetails(null);
    await refresh();
  }
  const lastScan = snapshot
    ? Math.max(0, Math.floor((now - snapshot.scannedAt) / 1000))
    : null;
  const stale = lastScan !== null && lastScan > 30;
  const page = heading(view, reviewHours, t);
  // The only count of these views: their panel has no title of its own.
  const counted =
    view === "system"
      ? groups.visible.length
      : view === "history"
        ? activity.length
        : 0;
  const headingCount = counted > 0 ? counted : null;

  return (
    <I18nProvider language={settings.language}>
      <div className="app-shell">
        <Sidebar
          {...{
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
            language: settings.language,
            setLanguage,
            android: android.snapshot && {
              count: android.snapshot.devices.length,
              attention: android.snapshot.devices.filter(needsAttention).length,
            },
          }}
        />
        <main>
          <header className="topbar" data-tauri-drag-region="deep">
            <div className="topbar-right">
              <span className={`live-status ${paused || stale ? "muted" : ""}`}>
                <span
                  className={`dot ${paused || stale ? "amber" : "green"}`}
                />
                {!snapshot
                  ? t.topbar.waiting
                  : paused
                    ? t.topbar.paused
                    : stale
                      ? t.topbar.stale
                      : t.topbar.live}
              </span>
              <button
                className="view-toggle"
                aria-pressed={simple}
                title={t.topbar.simpleViewHelp}
                onClick={() => void setSimple(!simple)}
              >
                <ListCollapse aria-hidden="true" size={15} />
                {t.topbar.simpleView}
              </button>
              <button
                className="icon-button"
                aria-label={paused ? t.topbar.resume : t.topbar.pause}
                onClick={() => setPaused(!paused)}
              >
                {paused ? (
                  <Play aria-hidden="true" size={15} />
                ) : (
                  <Pause aria-hidden="true" size={15} />
                )}
              </button>
            </div>
          </header>
          <div className={`main-content ${simple ? "simple" : ""}`}>
            <section className="page-heading">
              <div>
                <h1>
                  {page.title}
                  {headingCount !== null && (
                    <span className="count-badge heading-count">
                      {headingCount}
                    </span>
                  )}
                </h1>
                <p>{page.description}</p>
              </div>
              {/* History and Settings have nothing to scan. */}
              {view !== "history" && view !== "settings" && (
                <button
                  className="refresh-button"
                  onClick={() =>
                    void (view === "android" ? android.refresh() : refresh())
                  }
                  disabled={
                    (view === "android" ? android.loading : loading) ||
                    !api.native
                  }
                >
                  <RefreshCw
                    aria-hidden="true"
                    size={16}
                    className={
                      (view === "android" ? android.loading : loading)
                        ? "spin"
                        : ""
                    }
                  />
                  {(view === "android" ? android.loading : loading)
                    ? t.page.scanning
                    : t.page.refresh}
                  <kbd>⌘ R</kbd>
                </button>
              )}
            </section>
            {!api.native && (
              <div className="notice warning-notice">
                <TriangleAlert aria-hidden="true" size={18} />
                <div>
                  <strong>{t.page.webTitle}</strong>
                  <p>
                    {t.page.webBefore}
                    <code>npm run app:dev</code>
                    {t.page.webAfter}
                  </p>
                </div>
              </div>
            )}
            {error && (
              <div className="notice error-notice" role="alert">
                <TriangleAlert aria-hidden="true" size={18} />
                <div>
                  <strong>{t.page.scanFailed}</strong>
                  <p>{error}</p>
                </div>
                <button onClick={() => void refresh()}>{t.page.retry}</button>
              </div>
            )}
            {snapshot?.warnings.map((w) => (
              <div className="notice warning-notice" key={w}>
                <TriangleAlert aria-hidden="true" size={18} />
                <p>{w}</p>
              </div>
            ))}
            {view === "processes" && (
              <ProcessesPanel
                {...{
                  paused,
                  services,
                  busy,
                  resistant,
                  runStop: runner.run,
                  simple,
                }}
              />
            )}
            {view === "android" && (
              <>
                {android.error && (
                  <div className="notice error-notice" role="alert">
                    <TriangleAlert aria-hidden="true" size={18} />
                    <div>
                      <strong>{t.page.scanFailed}</strong>
                      <p>{android.error}</p>
                    </div>
                    <button onClick={() => void android.refresh()}>
                      {t.page.retry}
                    </button>
                  </div>
                )}
                <AndroidPanel
                  snapshot={android.snapshot}
                  refresh={android.refresh}
                  setToast={setToast}
                  copy={copy}
                />
              </>
            )}
            {view !== "history" &&
              view !== "settings" &&
              view !== "processes" &&
              view !== "android" && (
                <>
                  <ServicesPanel
                    {...{
                      project,
                      view,
                      query,
                      setQuery,
                      searchRef,
                      sort,
                      setSort,
                      loading,
                      snapshot,
                      groups: groups.entries,
                      busy,
                      resistant,
                      setDetails,
                      setConfirm,
                      open,
                      reviewHours,
                      simple,
                    }}
                    filters={
                      view !== "system" && (
                        <ViewChips
                          {...{
                            view,
                            devServices,
                            oldServices,
                            navigate,
                            reviewHours,
                          }}
                        />
                      )
                    }
                  />
                </>
              )}
            {view === "history" && (
              <ActivityPanel activity={activity} onClear={clear} />
            )}
            {view === "settings" && (
              <SettingsPanel
                settings={settings}
                setTrayMetrics={(value) => void setTrayMetrics(value)}
                save={async (next) => {
                  const saved = await saveSettings(next);
                  void refresh();
                  return saved;
                }}
              />
            )}
          </div>
        </main>
        {details && (
          <ServiceDetails
            {...{
              details,
              setDetails,
              resistant,
              busy,
              setConfirm,
              copy,
              openFolder,
            }}
            editor={settings.editor}
          />
        )}
        {confirm && (
          <StopConfirmation
            plan={stopPlan(confirm, services, t)}
            {...{ confirm, setConfirm, stop }}
          />
        )}
        {palette && (
          <CommandPalette
            {...{
              setPalette,
              paletteQuery,
              setPaletteQuery,
              services,
              refresh,
              setConfirm,
            }}
          />
        )}
        {toast && (
          <div className="toast" role="status">
            <ActivityIcon aria-hidden="true" size={18} />
            <span>{toast}</span>
            <button
              className="icon-button"
              onClick={() => setToast("")}
              aria-label={t.page.closeNotification}
            >
              <X aria-hidden="true" size={16} />
            </button>
          </div>
        )}
      </div>
    </I18nProvider>
  );
}
