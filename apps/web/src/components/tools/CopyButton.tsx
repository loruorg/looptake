/** Copies text and says so on the button. */
import { useEffect, useState } from 'react';

interface Props {
  readonly text: string;
  readonly label: string;
}

export default function CopyButton({ text, label }: Props) {
  const [state, setState] = useState<'idle' | 'copied' | 'refused'>('idle');

  useEffect(() => {
    if (state === 'idle') return;
    const timer = setTimeout(() => setState('idle'), 2000);
    return () => clearTimeout(timer);
  }, [state]);

  return (
    <button
      type="button"
      className="lt-btn lt-btn-primary"
      disabled={text === ''}
      onClick={() =>
        navigator.clipboard.writeText(text).then(
          () => setState('copied'),
          () => setState('refused'),
        )
      }
    >
      <span aria-live="polite">{state === 'copied' ? 'Copied' : state === 'refused' ? 'Select the text to copy it' : label}</span>
    </button>
  );
}
