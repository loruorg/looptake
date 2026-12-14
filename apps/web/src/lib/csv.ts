/** A small CSV reader for previews: quoted fields, doubled quotes, CRLF or LF. */

export interface CsvRecord {
  /** 1-based physical line the record starts on, as the API reports it. */
  readonly line: number;
  readonly fields: readonly string[];
}

export function parseCsv(text: string): CsvRecord[] {
  const body = text.startsWith('﻿') ? text.slice(1) : text;
  const records: CsvRecord[] = [];
  let fields: string[] = [];
  let value = '';
  let quoted = false;
  let line = 1;
  let start = 1;
  for (let i = 0; i < body.length; i += 1) {
    const ch = body[i];
    if (quoted) {
      if (ch === '"' && body[i + 1] === '"') {
        value += '"';
        i += 1;
      } else if (ch === '"') {
        quoted = false;
      } else {
        if (ch === '\n') line += 1;
        value += ch;
      }
      continue;
    }
    if (ch === '"' && value.trim() === '') {
      quoted = true;
      value = '';
    } else if (ch === ',') {
      fields.push(value);
      value = '';
    } else if (ch === '\n' || ch === '\r') {
      if (ch === '\r' && body[i + 1] === '\n') i += 1;
      fields.push(value);
      records.push({ line: start, fields });
      fields = [];
      value = '';
      line += 1;
      start = line;
    } else {
      value += ch;
    }
  }
  if (value !== '' || fields.length > 0) {
    fields.push(value);
    records.push({ line: start, fields });
  }
  return records.filter((record) => record.fields.some((f) => f.trim() !== ''));
}

/** Header names in any common spelling, to the API's column. */
export function csvColumn(name: string): string | null {
  const key = name.toLowerCase().replace(/[^a-z0-9]/g, '');
  const map: Record<string, string> = {
    prompt: 'prompt',
    length: 'length',
    format: 'format',
    scheduleat: 'schedule_at',
    scheduledtime: 'schedule_at',
    scheduledat: 'schedule_at',
    schedule: 'schedule_at',
    accounts: 'accounts',
    account: 'accounts',
    voice: 'voice',
    language: 'language',
    madeforkids: 'made_for_kids',
    broll: 'broll',
  };
  return map[key] ?? null;
}

/** `line 3: reason` lines out of an API refusal. */
export function rowErrors(message: string): Map<number, string> {
  const out = new Map<number, string>();
  for (const row of message.split('\n')) {
    const match = /^line (\d+): (.+)$/.exec(row.trim());
    if (match) out.set(Number(match[1]), match[2]);
  }
  return out;
}
