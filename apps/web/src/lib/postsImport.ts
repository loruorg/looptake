/**
 * The browser's half of `POST /posts/import`: two local refusals and a reader for rejection rows.
 *
 * The browser never parses the CSV; `apps/api/src/csv.rs` decides, via `validateOnly: true`.
 * A refused import answers 400 with a header sentence and one `line {n}: {reason}` per bad row
 * (a documented shape). If it cannot be parsed, the screen shows the raw message.
 */
import { IMPORT_MAX_BYTES, IMPORT_MAX_KIB } from '../data/importLimits';
import { VICEVOX } from '../data/platforms';

export { IMPORT_MAX_BYTES, IMPORT_MAX_KIB };

/** One rejected row, as the API named it: the line in the customer's own file, and why. */
export interface RejectedRow {
  /** 1-based, counting physical lines, so it is the number the customer's editor shows. */
  readonly line: number;
  readonly reason: string;
}

/**
 * The published shape of one rejection line. Anchored at both ends so a reason containing
 * `line 4: ` does not split a row.
 */
const REJECTION = /^line (\d+): (.+)$/;

/**
 * Every row the API named in a refusal, in order. Empty for a message with none (a 409, a rate
 * limit, a file-level refusal); the caller then shows the message itself.
 */
export function rejectedRows(message: string): readonly RejectedRow[] {
  const rows: RejectedRow[] = [];
  for (const raw of message.split('\n')) {
    const found = REJECTION.exec(raw.trim());
    if (!found) continue;
    const line = Number(found[1]);
    // A line number is a position in a file the customer can open. Zero is not one, and a value
    // too large to be exact is not one either, so both are dropped rather than rendered as a
    // coordinate somebody would go looking for.
    if (!Number.isSafeInteger(line) || line < 1) continue;
    rows.push({ line, reason: found[2] });
  }
  return rows;
}

/**
 * The file-level part of a refusal, which the API writes first, so the screen can show it above
 * the rows.
 */
export function rejectionHeadline(message: string): string {
  const head: string[] = [];
  for (const raw of message.split('\n')) {
    if (REJECTION.test(raw.trim())) break;
    head.push(raw);
  }
  return head.join('\n').trim();
}

/**
 * Why this file cannot be sent, or `null` when it can.
 *
 * Only the two checks the browser can answer with certainty; the rest needs the API. The size
 * limit is in UTF-8 bytes, not characters.
 */
export function fileRefusal(text: string): string | null {
  if (text.trim() === '') {
    return 'This file is empty. An import file starts with a header row naming its columns: caption, videoUrl, scheduledTime, hashtags.';
  }
  const bytes = new TextEncoder().encode(text).length;
  if (bytes > IMPORT_MAX_BYTES) {
    return `This file is ${Math.ceil(bytes / 1024)} KB and one import may carry ${IMPORT_MAX_KIB} KB. Split it and upload the parts.`;
  }
  return null;
}

/** Everything the screen has collected, before it becomes a request body. */
export interface ImportRequest {
  readonly csv: string;
  /** The ViceVox account ids the whole file publishes to. */
  readonly accounts: readonly string[];
  /** What the customer picked. There is no third value and no absent value at this seam. */
  readonly schedule: 'draft' | 'scheduled';
  readonly timezone: string;
  /** The stated declarations, or null where nothing is stated. */
  readonly declarations: Record<string, boolean> | null;
  /** True for the check that writes nothing. */
  readonly validateOnly: boolean;
  /**
   * The brand the customer is looking at, or null for the team's default.
   * Omitted from the body when null, so a later change of default brand is respected.
   */
  readonly workspaceId: string | null;
}

/**
 * The request body, built in one place so tests can assert it by value.
 *
 * `schedule` is exactly what the customer picked; `validateOnly` is sent only when true (an
 * unrequested key changes the derived idempotency key); `workspaceId` goes in the body, because
 * this endpoint does not read the query string.
 */
export function importBody(request: ImportRequest): Record<string, unknown> {
  const body: Record<string, unknown> = {
    csv: request.csv,
    // One account named twice is one target, not two posts to the same place.
    selectedAccounts: request.accounts.length > 0 ? { [VICEVOX.id]: [...new Set(request.accounts)] } : {},
    schedule: request.schedule,
    timezone: request.timezone,
  };
  if (request.declarations) body.declarations = request.declarations;
  if (request.validateOnly) body.validateOnly = true;
  // In the body: `POST /posts/import` reads `body.workspace_id` only, not `?workspaceId=`.
  // It also changes the derived idempotency key, as it should.
  if (request.workspaceId !== null) body.workspaceId = request.workspaceId;
  return body;
}

/** A minted idempotency key and the body fingerprint it was minted for. */
export interface MintedKey {
  readonly fingerprint: string;
  readonly key: string;
}

/**
 * The key to send with an import, minted once per body rather than once per press.
 *
 * A second press with the same body replays the stored response instead of importing twice; any
 * change to the body mints a new key. `mint` is injected for testing; if it returns `null`, the
 * header is omitted.
 */
export function importKey(
  previous: MintedKey | null,
  body: Record<string, unknown>,
  mint: () => string | null,
): MintedKey | null {
  const fingerprint = JSON.stringify(body);
  if (previous && previous.fingerprint === fingerprint) return previous;
  const key = mint();
  return key === null ? null : { fingerprint, key };
}

/** One row of the report `POST /posts/import` answers with, validated or created. */
export interface ImportedRow {
  readonly line: number;
  /** The resolved UTC instant, or null for a row with no `scheduledTime`. */
  readonly scheduledTime: string | null;
  /** Present exactly when a post was created, which is what tells a validation from an import. */
  readonly id?: string;
  readonly status?: string;
}

/** The whole report. */
export interface ImportReport {
  readonly validateOnly: boolean;
  readonly rows: number;
  readonly imported: number;
  readonly schedule: string;
  readonly timezone: string;
  readonly posts: readonly ImportedRow[];
}

/**
 * Read the report out of an API answer, defensively. `imported` and the ids are read as given,
 * so a screen never claims more posts than the API reported.
 */
export function readImportReport(data: unknown): ImportReport | null {
  if (typeof data !== 'object' || data === null) return null;
  const row = data as Record<string, unknown>;
  const posts = Array.isArray(row.posts) ? row.posts : [];
  return {
    validateOnly: row.validateOnly === true,
    rows: typeof row.rows === 'number' ? row.rows : posts.length,
    imported: typeof row.imported === 'number' ? row.imported : 0,
    schedule: typeof row.schedule === 'string' ? row.schedule : 'draft',
    timezone: typeof row.timezone === 'string' ? row.timezone : 'UTC',
    posts: posts.flatMap((entry): ImportedRow[] => {
      if (typeof entry !== 'object' || entry === null) return [];
      const cell = entry as Record<string, unknown>;
      if (typeof cell.line !== 'number') return [];
      return [
        {
          line: cell.line,
          scheduledTime: typeof cell.scheduledTime === 'string' ? cell.scheduledTime : null,
          ...(typeof cell.id === 'string' ? { id: cell.id } : {}),
          ...(typeof cell.status === 'string' ? { status: cell.status } : {}),
        },
      ];
    }),
  };
}

/**
 * Whether this report describes posts that now exist. Read off the returned ids, not off the
 * `validateOnly` the caller sent.
 */
export function createdAnything(report: ImportReport): boolean {
  return report.posts.some((post) => typeof post.id === 'string' && post.id !== '');
}
