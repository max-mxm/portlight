import { Box, FolderX, Layers3, Terminal } from "lucide-react";
import type { StopRequest } from "../types";
import type { StopKind, StopPlan } from "../services";
import { useT, type Messages } from "../i18n";
import { Modal } from "./Modal";
import { ConfirmActions } from "./ConfirmActions";

const icons: Record<StopKind, typeof Box> = {
  project: FolderX,
  group: Terminal,
  compose: Layers3,
  container: Box,
  process: Terminal,
};

/** Title, explanation and button of each kind of stop. */
function texts(
  request: StopRequest,
  { kind, name }: StopPlan,
  c: Messages["confirm"],
) {
  const { force } = request;
  const count =
    request.scope === "project"
      ? 0
      : kind === "group"
        ? request.service.launchGroup.length
        : request.service.composeContainers.length;
  const words: Record<StopKind, [string, string, string]> = {
    project: [
      force ? c.forceProjectTitle(name) : c.projectTitle(name),
      force ? c.forceGroupText : c.projectText,
      c.stopGroup,
    ],
    group: [
      force ? c.forceGroupTitle : c.groupTitle,
      force ? c.forceGroupText : c.groupText,
      c.stopProcesses(count),
    ],
    compose: [c.composeTitle, c.composeText, c.stopContainers(count)],
    container: [c.title, c.containerText, c.stop],
    process: [
      force ? c.forceTitle : c.title,
      force ? c.forceText : c.processText,
      c.stop,
    ],
  };
  const [title, explanation, button] = words[kind];
  return { title, explanation, button: force ? c.force : button };
}

export function StopConfirmation({
  confirm,
  plan,
  setConfirm,
  stop,
}: {
  confirm: StopRequest;
  plan: StopPlan;
  setConfirm: (v: null) => void;
  stop: (request: StopRequest) => Promise<void>;
}) {
  const c = useT().confirm;
  const { title, explanation, button } = texts(confirm, plan, c);
  const Icon = icons[plan.kind];
  return (
    <Modal title={title} onClose={() => setConfirm(null)}>
      <div className="confirm-content">
        <div className="confirm-service">
          <span className="service-icon">
            <Icon aria-hidden="true" size={22} />
          </span>
          <div>
            <strong>{plan.name}</strong>
            <span>
              {plan.context} · {plan.ports.map((p) => `:${p}`).join(", ")}
            </span>
          </div>
        </div>
        <p>{explanation}</p>
        {plan.processes.length > 0 && (
          <ul className="member-list" aria-label={c.processes}>
            {plan.processes.map((p) => (
              <li key={p.pid}>
                <span className="mono">{p.pid}</span>
                <strong>{p.name}</strong>
                {p.ports.length > 0 && (
                  <span className="mono">
                    {p.ports.map((port) => `:${port}`).join(" ")}
                  </span>
                )}
              </li>
            ))}
          </ul>
        )}
        {plan.containers.length > 0 && (
          <ul className="member-list" aria-label={c.containers}>
            {plan.containers.map((name) => (
              <li key={name}>
                <Box aria-hidden="true" size={13} />
                <strong>{name}</strong>
              </li>
            ))}
          </ul>
        )}
        <div className="confirm-command">
          <code>{plan.command}</code>
        </div>
        <ConfirmActions
          label={button}
          onCancel={() => setConfirm(null)}
          onConfirm={() => void stop(confirm)}
        />
      </div>
    </Modal>
  );
}
