import {
  ArrowDownUp,
  Check,
  ChevronDown,
  ChevronRight,
  ChevronsDownUp,
  ChevronsUpDown,
  Folder,
  Radio,
  RefreshCw,
  Search,
  ShieldCheck,
  Square,
  X,
} from "lucide-react";
import type { ReactNode, RefObject } from "react";
import type { Service, Snapshot, StopRequest, View } from "../types";
import { ServiceRow } from "./ServiceRow";
import { useT } from "../i18n";
import { useCollapsed } from "../hooks/useCollapsed";
import { resistantKey, type ServiceGroup } from "../services";
import { clockLabel, guideHours, guideTicks, thresholdAt } from "../guide";
interface Props {
  project: string;
  view: View;
  query: string;
  setQuery: (v: string) => void;
  searchRef: RefObject<HTMLInputElement | null>;
  sort: "project" | "age";
  setSort: (v: "project" | "age") => void;
  loading: boolean;
  snapshot: Snapshot | null;
  groups: ServiceGroup[];
  /** What is being stopped; null when no stop runs. */
  busy: string[] | null;
  resistant: Set<string>;
  setDetails: (s: Service) => void;
  setConfirm: (value: StopRequest) => void;
  open: (s: Service, port: number) => Promise<void>;
  reviewHours: number;
  simple: boolean;
  /** View chips shown in place of the panel title. */
  filters?: ReactNode;
}
export function ServicesPanel({
  project,
  view,
  query,
  setQuery,
  searchRef,
  sort,
  setSort,
  loading,
  snapshot,
  groups,
  busy,
  resistant,
  setDetails,
  setConfirm,
  open,
  reviewHours,
  simple,
  filters,
}: Props) {
  const t = useT();
  const l = t.services;
  const { collapsed, toggle, setAll } = useCollapsed();
  const names = groups.map((g) => g.id);
  const allCollapsed = names.length > 0 && names.every((n) => collapsed.has(n));
  const g = t.guide;
  const scannedAt = snapshot?.scannedAt ?? 0;
  const hours = guideHours(reviewHours);
  const ticks = scannedAt ? guideTicks(scannedAt, hours) : [];
  const time = (at: number) => clockLabel(at, scannedAt, t.locale);
  // The last labels would run under the now chip.
  const labelled = ticks.filter(({ x }) => x < 0.86).length;
  function stopGroup(name: string, items: Service[]) {
    const force = resistant.has(resistantKey("project", name));
    // A force stop only concerns the processes: containers are never forced.
    const members = items.filter(
      (s) => s.stoppable && (!force || s.kind !== "docker"),
    );
    if (members.length) setConfirm({ scope: "project", name, members, force });
  }
  return (
    <section className="services-panel" aria-label={l.label}>
      <div className="panel-toolbar">
        {filters ? (
          <div className="panel-title">
            <h2 className="sr-only">
              {project || (view === "all" ? l.running : t.views[view])}
            </h2>
            {filters}
          </div>
        ) : (
          // The page title already names the view and counts it.
          <h2 className="sr-only">
            {project || (view === "all" ? l.running : t.views[view])}
          </h2>
        )}
        <div className="toolbar-controls">
          {names.length > 1 && (
            <button
              className="icon-button collapse-all"
              aria-label={allCollapsed ? l.expandAll : l.collapseAll}
              title={allCollapsed ? l.expandAll : l.collapseAll}
              onClick={() => setAll(names, !allCollapsed)}
            >
              {allCollapsed ? (
                <ChevronsUpDown aria-hidden="true" size={17} />
              ) : (
                <ChevronsDownUp aria-hidden="true" size={17} />
              )}
            </button>
          )}
          <label className="search-box">
            <Search aria-hidden="true" size={16} />
            <input
              ref={searchRef}
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder={l.search}
              aria-label={l.searchLabel}
            />
            {query ? (
              <button onClick={() => setQuery("")} aria-label={l.clearSearch}>
                <X aria-hidden="true" size={14} />
              </button>
            ) : (
              <kbd>⌘ F</kbd>
            )}
          </label>
          <label className="sort-select">
            <ArrowDownUp aria-hidden="true" size={15} />
            <select
              aria-label={l.sortLabel}
              value={sort}
              onChange={(e) => setSort(e.target.value as typeof sort)}
            >
              <option value="project">{l.byProject}</option>
              <option value="age">{l.oldest}</option>
            </select>
            <ChevronDown aria-hidden="true" size={12} />
          </label>
        </div>
      </div>
      <div role="table" aria-label={l.table}>
        <div
          className={`table-heading ${simple ? "simple" : "guide"}`}
          role="row"
        >
          <span role="columnheader">{g.port}</span>
          <span role="columnheader">{g.service}</span>
          {simple ? (
            <span role="columnheader">{g.up}</span>
          ) : (
            <div role="columnheader" className="axis">
              <span className="sr-only">{g.timeline(hours)}</span>
              {ticks.map(({ at, x }, i) => (
                <span
                  key={at}
                  className={`tick ${i === 0 ? "first" : ""}`}
                  aria-hidden="true"
                  style={{ left: `${x * 100}%` }}
                >
                  {i < labelled && <span>{time(at)}</span>}
                </span>
              ))}
              <span
                className="threshold-line"
                aria-hidden="true"
                style={{ left: `${thresholdAt(reviewHours, hours) * 100}%` }}
              >
                <span title={g.threshold(reviewHours)}>
                  <span className="review-key" />
                  <span className="threshold-text">
                    {g.threshold(reviewHours)}
                  </span>
                  <span className="threshold-short">
                    {g.thresholdShort(reviewHours)}
                  </span>
                </span>
              </span>
              {scannedAt > 0 && (
                <span className="now-line" aria-hidden="true">
                  <span>
                    <span className="now-full">{g.now(time(scannedAt))}</span>
                    <span className="now-short">{time(scannedAt)}</span>
                  </span>
                </span>
              )}
            </div>
          )}
          <span role="columnheader">{l.columns.actions}</span>
        </div>
        {loading && !snapshot ? (
          <div className="empty-state">
            <RefreshCw aria-hidden="true" className="spin" size={24} />
            <h3>{l.loadingTitle}</h3>
            <p>{l.loadingText}</p>
          </div>
        ) : groups.length ? (
          groups.map(({ id, name, items }) => {
            // A search always shows its matches.
            const expanded = !collapsed.has(id) || query.trim() !== "";
            const key = resistantKey("project", name);
            const stoppable = items.filter((s) => s.stoppable).length;
            return (
              <div key={id} role="rowgroup">
                <div className="group-heading">
                  <button
                    className="group-toggle"
                    aria-expanded={expanded}
                    onClick={() => toggle(id)}
                  >
                    <ChevronRight
                      aria-hidden="true"
                      size={15}
                      className="group-chevron"
                    />
                    <Folder aria-hidden="true" size={15} />
                    <strong>{name}</strong>
                    <span>{l.count(items.length)}</span>
                  </button>
                  {sort === "project" && stoppable > 0 && (
                    <button
                      className="stop-button group-stop"
                      disabled={busy !== null}
                      title={l.stopGroupTitle(name)}
                      onClick={() => stopGroup(name, items)}
                    >
                      <Square aria-hidden="true" size={12} />
                      {busy?.includes(key)
                        ? t.row.stopping
                        : resistant.has(key)
                          ? l.forceGroup
                          : l.stopGroup}
                    </button>
                  )}
                </div>
                {expanded &&
                  items.map((s) => (
                    <ServiceRow
                      key={s.id}
                      service={s}
                      busy={busy?.includes(s.id) ?? false}
                      disabled={busy !== null}
                      onDetails={() => setDetails(s)}
                      reviewHours={reviewHours}
                      simple={simple}
                      hours={hours}
                      ticks={ticks.map((tick) => tick.x)}
                      scannedAt={scannedAt}
                      onStop={() =>
                        setConfirm({
                          service: s,
                          force: false,
                          scope: "service",
                        })
                      }
                      onOpen={(port) => void open(s, port)}
                    />
                  ))}
              </div>
            );
          })
        ) : (
          <div className="empty-state">
            <div className="empty-icon">
              {query ? (
                <Search aria-hidden="true" size={25} />
              ) : view === "old" ? (
                <Check aria-hidden="true" size={25} />
              ) : (
                <Radio aria-hidden="true" size={25} />
              )}
            </div>
            <h3>
              {query
                ? l.noMatch
                : !snapshot
                  ? l.emptyTitle
                  : view === "old"
                    ? l.upToDate
                    : l.emptyView}
            </h3>
            <p>
              {query
                ? l.noMatchText
                : !snapshot
                  ? l.emptyText
                  : view === "old"
                    ? l.upToDateText(reviewHours)
                    : l.emptyViewText}
            </p>
            {query && (
              <button className="secondary-button" onClick={() => setQuery("")}>
                {l.clearSearch}
              </button>
            )}
          </div>
        )}
      </div>
      {groups.length > 0 && (
        <div className="guide-legend">
          {simple ? (
            <>
              <span>
                <i className="key server" />
                {g.legendServer}
              </span>
              <span>
                <i className="key container" />
                {g.legendContainer}
              </span>
              <span>{g.ageLegend(reviewHours)}</span>
              <span>
                <i className="key review" />
                {g.legendReview(reviewHours)}
              </span>
            </>
          ) : (
            <>
              <span>
                <i className="key key-block server" />
                {g.legendServer}
              </span>
              <span>
                <i className="key key-block container" />
                {g.legendContainer}
              </span>
              <span>
                <i className="key review" />
                {g.legendReview(reviewHours)}
              </span>
              <span>
                <i className="key now" />
                {g.legendNow}
              </span>
              <span className="mono legend-window">{g.window(hours)}</span>
            </>
          )}
          {!simple && (
            <>
              <span>
                <span className="dot green" />
                {t.page.legendLocal}
              </span>
              <span>
                <span className="dot network" />
                {t.page.legendNetwork}
              </span>
            </>
          )}
        </div>
      )}
      <div className="panel-footer">
        <span>
          <ShieldCheck aria-hidden="true" size={14} /> {l.safety}
        </span>
        {/* The guide shows the scan time on its "now" line. */}
        {simple && (
          <span>
            {snapshot
              ? l.scannedAt(
                  new Date(snapshot.scannedAt).toLocaleTimeString(t.locale, {
                    hour: "2-digit",
                    minute: "2-digit",
                    second: "2-digit",
                  }),
                )
              : l.noScan}
          </span>
        )}
      </div>
    </section>
  );
}
