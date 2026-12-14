/**
 * B-roll on the Create screens: the cutaway counts a video can ask for, what they hold, and the
 * `broll` a request sends. The API refuses `broll` without a voice, so the forms never send one
 * without it, and the bulk total reads each CSV row as the API does.
 */
import { unitUsd } from '../data/plans';

/** The counts the API takes. */
export const BROLL_CHOICES = [0, 1, 2] as const;

/** What one cutaway uses of the plan, in USD at the provider's price, from the generated table. */
export const BROLL_USD = unitUsd('broll');

/** Whether a voice id means a voice-over. The forms and the API read `none` as no voice. */
export function hasVoice(voice: string | undefined): boolean {
  const id = voice?.trim().toLowerCase() ?? '';
  return id !== '' && id !== 'none';
}

/** The `broll` a request sends: nothing for none, or without a voice. */
export function brollField(cutaways: number, voice: boolean): { broll?: number } {
  return voice && cutaways > 0 ? { broll: cutaways } : {};
}

/** A choice as the select shows it. */
export function brollLabel(cutaways: number): string {
  if (cutaways <= 0) return 'None';
  return `${cutaways} ${cutaways === 1 ? 'cutaway' : 'cutaways'}`;
}

/** A CSV row as the bulk preview holds it: cells keyed by the API's column names. */
export interface BrollRow {
  readonly cells: Readonly<Record<string, string>>;
}

/**
 * The cutaways one CSV row asks for, as the API reads it: its own `broll`, else the batch's when
 * it has a voice. A count the API would refuse is 0 here; the row check reports it.
 */
export function rowCutaways(row: BrollRow, batch: number): number {
  const own = row.cells.broll?.trim() ?? '';
  if (own === '') return hasVoice(row.cells.voice) ? batch : 0;
  const count = Number(own);
  return BROLL_CHOICES.some((choice) => choice === count) && hasVoice(row.cells.voice) ? count : 0;
}

/** What a batch's B-roll holds of the plan, in USD, over every row. */
export function batchBrollUsd(rows: readonly BrollRow[], batch: number): number {
  return rows.reduce((sum, row) => sum + rowCutaways(row, batch) * BROLL_USD, 0);
}
