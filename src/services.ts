import type { Messages } from "./i18n";
import type {
  ProcessSummary,
  Service,
  StopRequest,
  StopScope,
  View,
} from "./types";
export const DEFAULT_REVIEW_HOURS = 8;
export function isOld(s: Service, reviewHours = DEFAULT_REVIEW_HOURS) {
  return s.kind === "process" && s.elapsedSeconds >= reviewHours * 3600;
}
export function visibleServices(
  services: Service[],
  view: View,
  query: string,
  project: string,
  reviewHours = DEFAULT_REVIEW_HOURS,
) {
  const term = query.toLocaleLowerCase().trim();
  return services.filter((s) => {
    const matchView =
      view === "all"
        ? s.kind !== "system" && s.kind !== "tool"
        : view === "old"
          ? isOld(s, reviewHours)
          : view === "system"
            ? s.kind === "system" || s.kind === "tool"
            : s.kind === view;
    return (
      matchView &&
      (!project || s.project === project) &&
      `${s.name} ${s.project} ${s.ports.join(" ")} ${s.pid} ${s.cwd} ${s.command}`
        .toLocaleLowerCase()
        .includes(term)
    );
  });
}
/** A heading of the service list. `id` is what stays folded between
 *  launches: the project, or "/age" (a folder name never holds a slash) for
 *  the single group of the uptime order, whatever the language. */
export interface ServiceGroup {
  id: string;
  name: string;
  items: Service[];
}
export const AGE_GROUP = "/age";
export function groupServices(
  visible: Service[],
  sort: "project" | "age",
  ageName: string,
): ServiceGroup[] {
  const items = [...visible].sort((a, b) =>
    sort === "age"
      ? b.elapsedSeconds - a.elapsedSeconds
      : a.project.localeCompare(b.project) || a.ports[0] - b.ports[0],
  );
  const groups = new Map<string, ServiceGroup>();
  for (const s of items) {
    const id = sort === "age" ? AGE_GROUP : s.project;
    const group = groups.get(id) ?? {
      id,
      name: sort === "age" ? ageName : s.project,
      items: [],
    };
    group.items.push(s);
    groups.set(id, group);
  }
  return [...groups.values()];
}
/** ":3000" or "3000" alone designates a port. */
export function portQuery(query: string): number | null {
  const match = /^:?(\d{1,5})$/.exec(query.trim());
  if (!match) return null;
  const port = Number(match[1]);
  return port > 0 && port <= 65535 ? port : null;
}
/** Palette results: exact port match for a port query, text search otherwise. */
export function paletteMatches(services: Service[], query: string) {
  const port = portQuery(query);
  const term = query.toLowerCase().trim();
  return services.filter((s) =>
    port !== null
      ? s.ports.includes(port)
      : `${s.name} ${s.project} ${s.ports.join(" ")}`
          .toLowerCase()
          .includes(term),
  );
}
/** Well-known ports that do not serve a web page. */
const NON_WEB_PORTS = new Set([
  22, 25, 53, 110, 143, 465, 587, 993, 995, 1025, 1433, 1521, 2375, 2376, 3306,
  4222, 5037, 5222, 5432, 5433, 5554, 5555, 5672, 6379, 6380, 9042, 9092, 11211,
  26257, 27017, 27018, 50051,
]);
export function isWebPort(port: number) {
  return !NON_WEB_PORTS.has(port);
}
export function duration(seconds: number, t: Messages) {
  const u = t.units;
  if (!seconds) return u.none;
  if (seconds < 60) return u.underMinute;
  if (seconds < 3600) return u.minutes(Math.floor(seconds / 60));
  if (seconds < 86400)
    return u.hours(
      Math.floor(seconds / 3600),
      Math.floor((seconds % 3600) / 60)
        .toString()
        .padStart(2, "0"),
    );
  return u.days(
    Math.floor(seconds / 86400),
    Math.floor((seconds % 86400) / 3600),
  );
}
export function memory(bytes: number | null, t: Messages) {
  if (bytes === null) return t.units.none;
  const mb = bytes / 1024 / 1024;
  if (mb < 1) return t.units.underMegabyte;
  if (mb < 1024) return t.units.megabytes(Math.round(mb));
  return t.units.gigabytes(
    (mb / 1024).toLocaleString(t.locale, { maximumFractionDigits: 1 }),
  );
}
export function cpu(percent: number | null, t: Messages) {
  if (percent === null) return t.units.none;
  return t.units.percent(
    percent.toLocaleString(t.locale, { maximumFractionDigits: 1 }),
  );
}
export function resistantKey(scope: StopScope, id: string) {
  return `${scope}:${id}`;
}
/** Processes signaled by a group stop: each launcher with its descendants. */
export function groupProcesses(members: Service[]): ProcessSummary[] {
  const seen = new Map<number, ProcessSummary>();
  for (const s of members.filter((s) => s.kind !== "docker")) {
    const group = s.launchGroup.length ? s.launchGroup : [s];
    for (const p of group)
      if (!seen.has(p.pid))
        seen.set(p.pid, {
          pid: p.pid,
          name: p.name,
          command: p.command,
          ports: p.ports,
        });
  }
  return [...seen.values()];
}
/** Containers stopped by a group stop: whole Compose projects, others alone. */
export function groupContainers(members: Service[]) {
  const names = new Set<string>();
  for (const s of members.filter((s) => s.kind === "docker"))
    for (const name of s.composeProject ? s.composeContainers : [s.name])
      names.add(name);
  return [...names].sort();
}
/** Group stop: one signal for the processes, one docker stop for the containers. */
export function groupStopCommand(members: Service[], force: boolean) {
  const pids = groupProcesses(members).map((p) => p.pid);
  const containers = groupContainers(members);
  return [
    pids.length ? `kill ${force ? "-KILL" : "-TERM"} ${pids.join(" ")}` : "",
    containers.length ? `docker stop ${containers.join(" ")}` : "",
  ]
    .filter(Boolean)
    .join("\n");
}
/** What the confirmation shows: an icon and the texts it picks. */
export type StopKind =
  "project" | "group" | "compose" | "container" | "process";
/** Everything a stop touches, worked out once for the confirmation, the
 *  progress marks and the history. */
export interface StopPlan {
  kind: StopKind;
  /** Remembers that a normal stop resisted, to offer the force stop. */
  key: string;
  /** Shown as "Stopping…" while it runs: the service row or the group. */
  mark: string;
  /** Group, Compose project or service name. */
  name: string;
  /** Project of the service, or how many services the group holds. */
  context: string;
  /** Ports of what was chosen, shown in the confirmation. */
  ports: number[];
  /** Every port the stop should free, for the history. */
  freed: number[];
  historyName: string;
  processes: ProcessSummary[];
  containers: string[];
  command: string;
}
const sortedPorts = (list: Service[]) =>
  [...new Set(list.flatMap((s) => s.ports))].sort((a, b) => a - b);
export function stopPlan(
  request: StopRequest,
  services: Service[],
  t: Messages,
): StopPlan {
  const { force } = request;
  if (request.scope === "project") {
    const { name, members } = request;
    const projects = new Set(members.map((m) => m.composeProject));
    const key = resistantKey("project", name);
    return {
      kind: "project",
      key,
      mark: key,
      name,
      context: t.confirm.projectSummary(members.length),
      ports: sortedPorts(members),
      freed: sortedPorts(
        services.filter(
          (x) =>
            members.some((m) => m.id === x.id) ||
            (x.composeProject !== null && projects.has(x.composeProject)),
        ),
      ),
      historyName: t.page.historyProject(name),
      processes: groupProcesses(members),
      containers: groupContainers(members),
      command: groupStopCommand(members, force),
    };
  }
  const { service: s, scope } = request;
  const base = {
    key: resistantKey(scope, s.id),
    mark: s.id,
    name: s.name,
    context: s.project,
    ports: sortedPorts([s]),
    freed: sortedPorts([s]),
    historyName: s.name,
    processes: [] as ProcessSummary[],
    containers: [] as string[],
    command: stopCommand(s, scope, force),
  };
  if (scope === "group")
    return {
      ...base,
      kind: "group",
      freed: [...new Set(s.launchGroup.flatMap((p) => p.ports))].sort(
        (a, b) => a - b,
      ),
      historyName: t.page.historyGroup(s.name),
      processes: s.launchGroup,
    };
  if (scope === "compose") {
    const project = s.composeProject ?? "";
    return {
      ...base,
      kind: "compose",
      name: project,
      freed: sortedPorts(services.filter((x) => x.composeProject === project)),
      historyName: t.page.historyCompose(project),
      containers: s.composeContainers,
    };
  }
  return { ...base, kind: s.kind === "docker" ? "container" : "process" };
}
/** Equivalent command shown before a stop, never executed by a shell. */
export function stopCommand(s: Service, scope: StopScope, force: boolean) {
  if (scope === "compose")
    return `docker stop ${s.composeContainers.join(" ")}`;
  const signal = force ? "-KILL" : "-TERM";
  if (scope === "group")
    return `kill ${signal} ${s.launchGroup.map((p) => p.pid).join(" ")}`;
  return force ? `kill -KILL ${s.pid}` : s.stopCommand;
}
/** "ghcr.io/org/postgres:16@sha256:…" → "postgres". */
export function imageName(image: string | null) {
  if (!image) return null;
  const withoutDigest = image.split("@")[0];
  const repository = withoutDigest.slice(withoutDigest.lastIndexOf("/") + 1);
  return repository.split(":")[0].toLowerCase() || null;
}
type ImageKind = keyof Messages["describe"]["images"];
/** Common development images, matched on the repository name. */
const IMAGES: [string, ImageKind][] = [
  ["pgadmin", "pgadmin"],
  ["adminer", "adminer"],
  ["postgres", "postgres"],
  ["postgis", "postgres"],
  ["timescale", "postgres"],
  ["mysql", "mysql"],
  ["mariadb", "mariadb"],
  ["mongo", "mongo"],
  ["clickhouse", "clickhouse"],
  ["redis", "redis"],
  ["valkey", "valkey"],
  ["memcached", "memcached"],
  ["mailpit", "mail"],
  ["mailhog", "mail"],
  ["maildev", "mail"],
  ["minio", "minio"],
  ["localstack", "localstack"],
  ["rabbitmq", "rabbitmq"],
  ["kafka", "kafka"],
  ["redpanda", "redpanda"],
  ["nats", "nats"],
  ["elasticsearch", "search"],
  ["opensearch", "search"],
  ["meilisearch", "search"],
  ["typesense", "search"],
  ["keycloak", "keycloak"],
  ["powersync", "powersync"],
  ["grafana", "grafana"],
  ["prometheus", "prometheus"],
  ["jaeger", "jaeger"],
  ["nginx", "web"],
  ["caddy", "web"],
  ["traefik", "proxy"],
];
export function serviceDescription(s: Service, t: Messages) {
  const d = t.describe;
  if (s.kind === "docker") {
    const name = imageName(s.image);
    if (!name) return d.container;
    const kind = IMAGES.find(([pattern]) => name.includes(pattern))?.[1];
    return kind ? d.images[kind] : d.containerOf(name);
  }
  return s.name === "Next.js"
    ? d.nextjs
    : s.name === "Vite"
      ? d.vite
      : s.kind === "tool"
        ? d.tool
        : s.kind === "system"
          ? d.system
          : d.server;
}
