/**
 * Revise: notes on a take ("open on his face, the line sounds stiff") turned into a new prompt in
 * the Director, ready to run as a draft. The writer keeps everything the notes do not mention.
 */
import { useId, useState } from 'react';
import { LoopMark } from '../ScreenState.tsx';

/** The longest notes the API takes. Mirrors `MAX_NOTES_CHARS` in the API. */
const MAX_NOTES = 1000;

interface Props {
  /** Writes the new prompt; answers an error message, or null when the Director has it. */
  readonly onRevise: (notes: string) => Promise<string | null>;
}

export default function ReviseTake({ onRevise }: Props) {
  const id = useId();
  const [open, setOpen] = useState(false);
  const [notes, setNotes] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  if (!open) {
    return (
      <button type="button" className="lt-btn lt-btn-ghost lt-btn-sm" onClick={() => setOpen(true)}>
        Revise
      </button>
    );
  }

  async function submit() {
    const trimmed = notes.trim();
    if (trimmed === '' || busy) return;
    setBusy(true);
    setError(null);
    const failed = await onRevise(trimmed);
    setBusy(false);
    if (failed === null) {
      setOpen(false);
      setNotes('');
    } else {
      setError(failed);
    }
  }

  return (
    <form
      className="lt-lab-revise"
      onSubmit={(event) => {
        event.preventDefault();
        void submit();
      }}
    >
      <label className="lt-label" htmlFor={id}>
        What to change
      </label>
      <textarea
        id={id}
        className="lt-input"
        rows={2}
        maxLength={MAX_NOTES}
        value={notes}
        placeholder="Open on his face. The line sounds stiff. Cut the zoom at the end."
        onChange={(event) => setNotes(event.target.value)}
        aria-describedby={error ? `${id}-error` : undefined}
        autoFocus
      />
      {error && (
        <p className="lt-lab-cell-error lt-label" id={`${id}-error`}>
          {error}
        </p>
      )}
      <div className="lt-cluster">
        <button type="submit" className="lt-btn lt-btn-quiet lt-btn-sm" aria-busy={busy} disabled={notes.trim() === ''}>
          {busy ? (
            <>
              <LoopMark /> Writing
            </>
          ) : (
            'Write the new prompt'
          )}
        </button>
        <button type="button" className="lt-btn lt-btn-ghost lt-btn-sm" onClick={() => setOpen(false)}>
          Cancel
        </button>
      </div>
    </form>
  );
}
