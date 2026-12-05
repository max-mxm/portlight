import { useState } from "react";
import { Copy, Play, TriangleAlert } from "lucide-react";
import * as api from "../api";
import type { AndroidDevice, AndroidSnapshot, Avd } from "../types";
import { useT } from "../i18n";
import {
  androidGroups,
  androidVersion,
  effectiveState,
  tone,
  type AndroidTone,
} from "../android";

interface Props {
  snapshot: AndroidSnapshot | null;
  refresh: () => Promise<void>;
  setToast: (value: string) => void;
  copy: (text: string) => Promise<boolean>;
}

/** Square of colour and short label: transport for a phone, port for an emulator. */
function Ident({ tone, label }: { tone: AndroidTone; label: string }) {
  return <span className={`android-ident ${tone}`}>{label}</span>;
}

function CopySerial({
  serial,
  copy,
  setToast,
}: Pick<Props, "copy" | "setToast"> & { serial: string }) {
  const a = useT().android;
  if (!serial) return null;
  return (
    <button
      className="icon-button"
      title={a.copySerial(serial)}
      aria-label={a.copySerial(serial)}
      onClick={async () => {
        if (await copy(serial)) setToast(a.copied(serial));
      }}
    >
      <Copy aria-hidden="true" size={15} />
    </button>
  );
}

function DeviceRow({
  device,
  avd,
  adbFound,
  copy,
  setToast,
}: Pick<Props, "copy" | "setToast"> & {
  device: AndroidDevice;
  avd?: Avd | null;
  adbFound: boolean;
}) {
  const t = useT();
  const a = t.android;
  const state = effectiveState(device);
  const emulator = device.transport === "emulator";
  const name = emulator
    ? (avd?.displayName ?? device.avd?.replace(/_/g, " ") ?? device.model)
    : (device.model ?? device.manufacturer);
  const hint =
    state === "usbOnly"
      ? !adbFound
        ? a.hints.usbOnlyNoAdb
        : device.adbInterface
          ? a.hints.usbOnlyAdb
          : a.hints.usbOnly
      : state in a.hints
        ? a.hints[state as keyof typeof a.hints]
        : null;
  const details = [
    !emulator && device.model ? device.manufacturer : null,
    androidVersion(device.androidVersion, device.sdk ?? avd?.api ?? null),
    emulator ? avd?.abi : null,
    device.battery !== null
      ? `${a.battery(device.battery)}${device.charging ? ` · ${a.charging}` : ""}`
      : null,
  ].filter(Boolean);
  return (
    <li className="android-row">
      <Ident
        tone={tone(device)}
        label={
          emulator && device.port
            ? String(device.port)
            : a.transports[device.transport]
        }
      />
      <div className="android-name">
        <strong>{name ?? device.serial}</strong>
        <span title={[...details, device.serial].filter(Boolean).join(" · ")}>
          {details.join(" · ") || a.transports[device.transport]}
          {device.serial && (
            <>
              {" · "}
              <code title={a.serial}>{device.serial}</code>
            </>
          )}
        </span>
      </div>
      <div className="android-state">
        <strong>{a.states[state]}</strong>
        {hint && <small>{hint}</small>}
      </div>
      <div className="row-actions">
        <CopySerial serial={device.serial} copy={copy} setToast={setToast} />
      </div>
    </li>
  );
}

function AvdRow({
  avd,
  canLaunch,
  launching,
  launch,
}: {
  avd: Avd;
  canLaunch: boolean;
  launching: boolean;
  launch: (avd: Avd) => void;
}) {
  const a = useT().android;
  const details = [androidVersion(null, avd.api), avd.tag, avd.abi].filter(
    Boolean,
  );
  return (
    <li className="android-row">
      <Ident tone="idle" label="AVD" />
      <div className="android-name">
        <strong>{avd.displayName}</strong>
        <span>{details.join(" · ")}</span>
      </div>
      <div className="android-state">
        <strong>{a.states.stopped}</strong>
      </div>
      <div className="row-actions">
        <button
          className="stop-button launch-button"
          title={a.launchTitle(avd.displayName)}
          disabled={!canLaunch || launching}
          onClick={() => launch(avd)}
        >
          <Play aria-hidden="true" size={13} />
          {launching ? a.launching : a.launch}
        </button>
      </div>
    </li>
  );
}

function Group({
  title,
  children,
}: {
  title: string;
  children: React.ReactNode;
}) {
  return (
    <>
      <div className="group-heading">
        <strong>{title}</strong>
      </div>
      <ul className="android-list" aria-label={title}>
        {children}
      </ul>
    </>
  );
}

export function AndroidPanel({ snapshot, refresh, setToast, copy }: Props) {
  const t = useT();
  const a = t.android;
  const [launching, setLaunching] = useState<string | null>(null);
  const { phones, running, stopped, attention } = androidGroups(snapshot);
  const adbFound = !snapshot || snapshot.adbPath !== null;
  const canLaunch = Boolean(snapshot?.emulatorPath);

  async function launch(avd: Avd) {
    setLaunching(avd.name);
    try {
      setToast(await api.launchEmulator(avd.name));
      // The emulator appears in ADB a few seconds later.
      setTimeout(() => void refresh(), 2500);
    } catch (e) {
      setToast(String(e));
    } finally {
      setLaunching(null);
    }
  }

  return (
    <section className="services-panel android-panel" aria-label={a.label}>
      <h2 className="sr-only">{a.label}</h2>
      {/* Only what needs the user: the page title and the sidebar count the rest. */}
      {attention > 0 && (
        <div className="panel-toolbar">
          <p className="android-summary attention">
            <span className="chip-key" aria-hidden="true" />
            {a.attention(attention)}
          </p>
        </div>
      )}
      {!adbFound && (
        <div className="notice warning-notice android-notice">
          <TriangleAlert aria-hidden="true" size={18} />
          <div>
            <strong>{a.adbMissing}</strong>
            <p>{a.adbMissingText}</p>
          </div>
        </div>
      )}
      {snapshot?.warnings.map((w) => (
        <div className="notice warning-notice android-notice" key={w}>
          <TriangleAlert aria-hidden="true" size={18} />
          <p>{w}</p>
        </div>
      ))}
      <Group title={a.phones}>
        {phones.length ? (
          phones.map((d) => (
            <DeviceRow
              key={`${d.state}:${d.serial}`}
              device={d}
              adbFound={adbFound}
              copy={copy}
              setToast={setToast}
            />
          ))
        ) : (
          <li className="android-empty">{a.noPhone}</li>
        )}
      </Group>
      <Group title={a.emulators}>
        {running.map(({ device, avd }) => (
          <DeviceRow
            key={device.serial}
            device={device}
            avd={avd}
            adbFound={adbFound}
            copy={copy}
            setToast={setToast}
          />
        ))}
        {stopped.map((avd) => (
          <AvdRow
            key={avd.name}
            avd={avd}
            canLaunch={canLaunch}
            launching={launching === avd.name}
            launch={(x) => void launch(x)}
          />
        ))}
        {!running.length && !stopped.length && (
          <li className="android-empty">{a.noEmulator}</li>
        )}
        {snapshot && stopped.length > 0 && !canLaunch && (
          <li className="android-empty">{a.noEmulatorTool}</li>
        )}
      </Group>
      <div className="panel-footer">
        <span>{a.privacy}</span>
        <span className="android-legend">
          <span>
            <Ident tone="ready" label="" /> {a.legendReady}
          </span>
          <span>
            <Ident tone="attention" label="" /> {a.legendAttention}
          </span>
          <span>
            <Ident tone="starting" label="" /> {a.legendStarting}
          </span>
          <span>
            <Ident tone="idle" label="" /> {a.legendIdle}
          </span>
        </span>
        {snapshot?.adbPath && (
          <code className="android-path">{a.adbAt(snapshot.adbPath)}</code>
        )}
      </div>
    </section>
  );
}
