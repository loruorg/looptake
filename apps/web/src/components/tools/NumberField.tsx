/** A labelled number, kept as the text the person typed so a half-typed value is never rewritten. */
import { useId } from 'react';

interface Props {
  readonly label: string;
  readonly value: string;
  readonly onChange: (value: string) => void;
  /** After the number: "%", "hours". */
  readonly unit?: string;
  readonly step?: string;
}

/** The number in a field: zero when it is empty, negative or not a number. */
export function amount(value: string): number {
  const number = Number(value);
  return Number.isFinite(number) && number > 0 ? number : 0;
}

export default function NumberField({ label, value, onChange, unit, step = '1' }: Props) {
  const id = useId();
  return (
    <div className="lt-field">
      <label htmlFor={id}>{label}</label>
      <div className="lt-tool-number">
        <input
          id={id}
          className="lt-input"
          type="number"
          inputMode="decimal"
          min={0}
          step={step}
          value={value}
          onChange={(event) => onChange(event.target.value)}
        />
        {unit && <span>{unit}</span>}
      </div>
    </div>
  );
}
