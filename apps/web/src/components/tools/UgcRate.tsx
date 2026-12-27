/** The UGC rate calculator: a creator's own numbers in, a quote to paste into a mail out. */
import { useId, useState } from 'react';
import { quoteText, ugcQuote, type UgcJob } from '../../lib/tools/ugcRate';
import CopyButton from './CopyButton';
import NumberField, { amount } from './NumberField';

const CURRENCIES = ['USD', 'EUR', 'GBP', 'CAD', 'AUD'] as const;
type Currency = (typeof CURRENCIES)[number];

type Field = keyof UgcJob;

const FIELDS: readonly { readonly key: Field; readonly label: string; readonly unit?: string; readonly step?: string }[] = [
  { key: 'videos', label: 'Videos' },
  { key: 'hoursPerVideo', label: 'Hours for each video', unit: 'h', step: '0.5' },
  { key: 'hourlyRate', label: 'Your hourly rate' },
  { key: 'expenses', label: 'Expenses for the job' },
  { key: 'usagePercent', label: 'Paid usage, each month', unit: '%' },
  { key: 'usageMonths', label: 'Months of paid usage' },
  { key: 'rushPercent', label: 'Rush fee', unit: '%' },
];

const START: Readonly<Record<Field, string>> = {
  videos: '3',
  hoursPerVideo: '4',
  hourlyRate: '45',
  expenses: '0',
  usagePercent: '30',
  usageMonths: '1',
  rushPercent: '0',
};

export default function UgcRate() {
  const id = useId();
  const [values, setValues] = useState(START);
  const [currency, setCurrency] = useState<Currency>('USD');
  const job = Object.fromEntries(FIELDS.map(({ key }) => [key, amount(values[key])])) as Record<Field, number>;
  const quote = ugcQuote(job);
  const money = (value: number) =>
    value.toLocaleString('en-US', { style: 'currency', currency, minimumFractionDigits: Number.isInteger(value) ? 0 : 2 });

  return (
    <div className="lt-tool">
      <div className="lt-tool-in">
        <div className="lt-tool-pair">
          {FIELDS.map(({ key, label, unit, step }) => (
            <NumberField
              key={key}
              label={label}
              unit={unit}
              step={step}
              value={values[key]}
              onChange={(value) => setValues({ ...values, [key]: value })}
            />
          ))}
          <div className="lt-field">
            <label htmlFor={`${id}-currency`}>Currency</label>
            <select id={`${id}-currency`} className="lt-input" value={currency} onChange={(event) => setCurrency(event.target.value as Currency)}>
              {CURRENCIES.map((code) => (
                <option key={code}>{code}</option>
              ))}
            </select>
          </div>
        </div>
      </div>

      <div className="lt-tool-out">
        <p className="lt-tool-figure" aria-live="polite">
          {money(quote.total)}
        </p>
        <p>{money(quote.perVideo)} for each video</p>
        <pre className="lt-tool-text">{quoteText(job, quote, money)}</pre>
        <div className="lt-actions">
          <CopyButton text={quoteText(job, quote, money)} label="Copy the quote" />
        </div>
      </div>
    </div>
  );
}
