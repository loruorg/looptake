/** A drop target that is also a file button. The file stays in the browser. */
import { useState } from 'react';
import type { DragEvent } from 'react';

interface Props {
  /** The `accept` of the file input, such as `video/*`. */
  readonly accept: string;
  readonly title: string;
  readonly hint: string;
  readonly onFile: (file: File) => void;
}

export default function FileDrop({ accept, title, hint, onFile }: Props) {
  const [over, setOver] = useState(false);

  function drop(event: DragEvent) {
    event.preventDefault();
    setOver(false);
    const file = event.dataTransfer.files[0];
    if (file) onFile(file);
  }

  return (
    <label
      className="lt-tool-drop"
      data-over={over ? '' : undefined}
      onDragOver={(event) => {
        event.preventDefault();
        setOver(true);
      }}
      onDragLeave={() => setOver(false)}
      onDrop={drop}
    >
      <input
        className="lt-sr-only"
        type="file"
        accept={accept}
        onChange={(event) => {
          const file = event.target.files?.[0];
          // Cleared so that the same file can be chosen again.
          event.target.value = '';
          if (file) onFile(file);
        }}
      />
      <b>{title}</b>
      <span>{hint}</span>
    </label>
  );
}
