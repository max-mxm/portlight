import { useT } from "../i18n";

/** Cancel and the stop button of a confirmation. Cancel is the default
 *  answer: Return never stops anything by surprise. */
export function ConfirmActions({
  label,
  onCancel,
  onConfirm,
}: {
  label: string;
  onCancel: () => void;
  onConfirm: () => void;
}) {
  const t = useT();
  return (
    <div className="modal-actions">
      <button className="secondary-button" data-autofocus onClick={onCancel}>
        {t.common.cancel}
      </button>
      <button className="danger-button" onClick={onConfirm}>
        {label}
      </button>
    </div>
  );
}
