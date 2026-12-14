/**
 * The confirmation for an irreversible press, which states the cost before the click.
 *
 * A native `<dialog>` with `showModal()`. Cancel takes the initial focus. The confirm button dims
 * (`aria-disabled`) while the call runs, and Escape is blocked then.
 */
import { useEffect, useId, useRef } from 'react';
import type { ReactNode } from 'react';
import { apiErrorMessage } from '../../lib/api';

interface Props {
  readonly open: boolean;
  readonly title: string;
  /** The consequence, in plain words. What happens, and what cannot be taken back. */
  readonly children: ReactNode;
  /**
   * What the press costs: a share of the month, a published post, a token that stops working. Rendered in
   * its own box directly above the buttons, so it is read on the way to the click.
   */
  readonly cost?: ReactNode;
  readonly confirmLabel: string;
  readonly busyLabel?: string;
  readonly cancelLabel?: string;
  /** `danger` paints the confirming button red. Reserved for a press that destroys something. */
  readonly tone?: 'danger' | 'primary';
  readonly busy?: boolean;
  /**
   * A failure from the confirmed call, shown inside the dialog rather than behind it. A string is
   * shown as is.
   */
  readonly error?: unknown;
  readonly onConfirm: () => void;
  readonly onCancel: () => void;
}

export default function Confirm({
  open,
  title,
  children,
  cost,
  confirmLabel,
  busyLabel,
  cancelLabel = 'Cancel',
  tone = 'primary',
  busy = false,
  error = null,
  onConfirm,
  onCancel,
}: Props) {
  const ref = useRef<HTMLDialogElement>(null);
  // A screen can hold more than one of these — the key screen has a create confirm and a revoke
  // confirm mounted at once — and two elements sharing an id is a label that points at whichever
  // one the browser found first.
  const titleId = useId();

  useEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;
    if (open && !dialog.open) dialog.showModal();
    if (!open && dialog.open) dialog.close();
  }, [open]);

  useEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;

    // `cancel` fires for Escape. Preventing it while busy keeps the dialog up until the call
    // this dialog started has an answer.
    const onCancelEvent = (event: Event) => {
      if (busy) event.preventDefault();
    };
    // `close` fires however it closed, including Escape, so the parent's state follows the
    // element rather than the two drifting apart.
    const onClose = () => {
      if (open) onCancel();
    };

    dialog.addEventListener('cancel', onCancelEvent);
    dialog.addEventListener('close', onClose);
    return () => {
      dialog.removeEventListener('cancel', onCancelEvent);
      dialog.removeEventListener('close', onClose);
    };
  }, [busy, open, onCancel]);

  return (
    <dialog className="lt-dialog" ref={ref} aria-labelledby={titleId}>
      <h2 id={titleId}>{title}</h2>
      {children}

      {cost && <p className="lt-cost">{cost}</p>}

      {error != null && (
        <p className="lt-error" role="alert">
          {typeof error === 'string' ? error : apiErrorMessage(error)}
        </p>
      )}

      <div className="lt-dialog-actions">
        <button
          type="button"
          className="lt-btn lt-btn-quiet"
          onClick={onCancel}
          autoFocus
          disabled={busy}
        >
          {cancelLabel}
        </button>
        {/* `aria-disabled` plus a guard, not `disabled`, so focus stays in the dialog. */}
        <button
          type="button"
          className={`lt-btn ${tone === 'danger' ? 'lt-btn-danger' : 'lt-btn-primary'}`}
          onClick={() => {
            if (busy) return;
            onConfirm();
          }}
          aria-busy={busy}
          aria-disabled={busy}
        >
          {busy ? (busyLabel ?? 'Working') : confirmLabel}
        </button>
      </div>
    </dialog>
  );
}
