/**
 * The bulk import screen: a CSV in, a calendar out, via `POST /posts/import`.
 *
 * The browser does not parse the file (see `lib/postsImport.ts`). Check (`validateOnly`) is the
 * primary action first and shows each row's resolved UTC instant, which catches a wrong timezone.
 * Import holds every row as a draft unless `scheduled` is chosen. Refusals are shown row by row.
 * The idempotency key is per body, so a second press replays (`importKey`).
 */
import { useCallback, useEffect, useId, useMemo, useState } from 'react';
import type { ChangeEvent } from 'react';
import {
  API_V1,
  apiErrorMessage,
  apiRequest,
  field,
  needsAccount,
  newIdempotencyKey,
} from '../../lib/api';
import { VICEVOX, isNetwork } from '../../data/platforms';
import { NetworkMark } from './PlatformIcon';
import DeclarationFields from './DeclarationFields';
import {
  NOTHING_STATED,
  declarationProblems,
  declarationsBody,
} from '../../lib/declarations';
import type { DeclarationState } from '../../lib/declarations';
import { browserTimeZone, knownTimeZones } from '../../lib/posts';
import {
  IMPORT_MAX_KIB,
  createdAnything,
  fileRefusal,
  importBody,
  importKey,
  readImportReport,
  rejectedRows,
  rejectionHeadline,
} from '../../lib/postsImport';
import type { ImportReport, MintedKey, RejectedRow } from '../../lib/postsImport';
import { IMPORT_MAX_ROWS } from '../../data/importLimits';
import { currentWorkspaceId, withWorkspace } from '../../lib/workspace';
import { Failed, Loading } from './ScreenState';

/** A ViceVox account. `network` is where ViceVox publishes it, such as `tiktok` or `linkedin`. */
interface AccountView {
  readonly id: string;
  readonly network: string | null;
  readonly handle: string;
}

function readString(source: unknown, key: string): string | null {
  const value = field(source, key);
  return typeof value === 'string' && value.length > 0 ? value : null;
}

function parseAccount(value: unknown): AccountView | null {
  const id = readString(value, 'id');
  if (!id || readString(value, 'platform') !== VICEVOX.id) return null;
  return { id, network: readString(value, 'vicevoxPlatform'), handle: readString(value, 'handle') ?? id };
}

/**
 * A header-row template to download, since the endpoint refuses unknown columns. Required columns
 * first; the example row is meant to be overwritten.
 */
const TEMPLATE = [
  'caption,videoUrl,scheduledTime,hashtags',
  'One stockout costs more than a year of forecasting,https://cdn.example/stockout.mp4,2026-09-01 15:00,retail ops',
].join('\n');

/** What the screen is currently doing, so two presses cannot overlap. */
type Busy = null | 'validate' | 'import';

export default function Import() {
  const idPrefix = useId();
  const workspaceId = useMemo(() => currentWorkspaceId(), []);

  const [csv, setCsv] = useState('');
  const [fileName, setFileName] = useState<string | null>(null);
  const [fileError, setFileError] = useState<string | null>(null);

  const [accounts, setAccounts] = useState<readonly AccountView[] | null>(null);
  const [accountsError, setAccountsError] = useState<string | null>(null);
  const [chosenIds, setChosenIds] = useState<readonly string[]>([]);

  const [timezone, setTimezone] = useState(() => browserTimeZone());
  const [schedule, setSchedule] = useState<'draft' | 'scheduled'>('draft');
  const [declarations, setDeclarations] = useState<DeclarationState>(NOTHING_STATED);

  const [busy, setBusy] = useState<Busy>(null);
  /* The idempotency key, minted once per body. The rule and its argument are at `importKey`. */
  const [minted, setMinted] = useState<MintedKey | null>(null);
  const [report, setReport] = useState<ImportReport | null>(null);
  const [refusal, setRefusal] = useState<{ headline: string; rows: readonly RejectedRow[] } | null>(null);
  const [announcement, setAnnouncement] = useState('');

  useEffect(() => {
    const controller = new AbortController();
    apiRequest<unknown>('GET', withWorkspace(`${API_V1}/accounts?ownerType=brand`, workspaceId), {
      signal: controller.signal,
    })
      .then((data) => {
        setAccounts(
          Array.isArray(data) ? data.map(parseAccount).filter((a): a is AccountView => a !== null) : [],
        );
      })
      .catch((error: unknown) => {
        if (error instanceof DOMException && error.name === 'AbortError') return;
        setAccountsError(needsAccount(error) ? 'Sign in to read this workspace’s accounts.' : apiErrorMessage(error));
      });
    return () => controller.abort();
  }, [workspaceId]);

  const chosen = useMemo(
    () => (accounts ?? []).filter((account) => chosenIds.includes(account.id)),
    [accounts, chosenIds],
  );
  /* The networks with their own rules that the chosen accounts publish to. */
  const chosenPlatforms = useMemo(
    () => [...new Set(chosen.flatMap((account) => (isNetwork(account.network) ? [account.network] : [])))],
    [chosen],
  );

  /*
    The declarations refusal for the networks the file reaches, as in the composer.
  */
  const problems = useMemo(
    () => declarationProblems(declarations, chosenPlatforms),
    [declarations, chosenPlatforms],
  );
  const declarationsIncomplete = Object.keys(problems).length > 0;

  const onFile = useCallback((event: ChangeEvent<HTMLInputElement>) => {
    const picked = event.target.files?.[0];
    if (!picked) return;
    setFileName(picked.name);
    setReport(null);
    setRefusal(null);
    picked
      .text()
      .then((text) => {
        setCsv(text);
        setFileError(fileRefusal(text));
      })
      .catch(() => {
        setCsv('');
        setFileError('That file could not be read. Try saving it again as CSV.');
      });
    // So the same file can be picked twice after an edit on disk.
    event.target.value = '';
  }, []);

  const onPaste = useCallback((event: ChangeEvent<HTMLTextAreaElement>) => {
    const text = event.target.value;
    setCsv(text);
    setFileName(null);
    setReport(null);
    setRefusal(null);
    setFileError(text === '' ? null : fileRefusal(text));
  }, []);

  const send = useCallback(
    async (validateOnly: boolean) => {
      const stopper = fileRefusal(csv);
      if (stopper) {
        setFileError(stopper);
        return;
      }
      if (chosen.length === 0 || declarationsIncomplete) return;

      setBusy(validateOnly ? 'validate' : 'import');
      setRefusal(null);
      if (!validateOnly) setReport(null);

      // Built by `importBody`, so the `schedule` value (held or sent) is tested.
      const stated = declarationsBody(declarations, chosenPlatforms);
      const body = importBody({
        csv,
        accounts: chosen.map((account) => account.id),
        schedule,
        timezone,
        declarations: stated,
        validateOnly,
        workspaceId,
      });

      // Only on the write. A validation creates nothing, so there is no second hundred posts for a
      // replay to protect against — and a stored response for a check would replay a stale answer
      // about a file the customer has since fixed. The decision itself is `importKey`, in the
      // module the test runner executes, for the reason `importBody` is there.
      const carried = validateOnly ? null : importKey(minted, body, newIdempotencyKey);
      if (carried && carried !== minted) setMinted(carried);
      const idempotencyKey = carried?.key ?? null;
      try {
        // A plain path. `withWorkspace` appends `?workspaceId=` and this endpoint has no `Query`
        // extractor — `import_inner` reads `body.workspace_id` and nothing else — so the query
        // string was a value the customer picked going nowhere, which is this repository's
        // most-catalogued defect. The brand now travels in the body, through `importBody`.
        const data = await apiRequest<unknown>('POST', `${API_V1}/posts/import`, {
          body,
          // `newIdempotencyKey` answers null where the browser has no `crypto.randomUUID`, and the
          // key is omitted rather than sent empty in that case: an `Idempotency-Key: ` header would
          // be a promise the API cannot keep.
          ...(idempotencyKey === null ? {} : { idempotencyKey }),
        });
        const parsed = readImportReport(data);
        setReport(parsed);
        setAnnouncement(
          parsed && createdAnything(parsed)
            ? `${parsed.imported} posts imported as ${parsed.schedule === 'draft' ? 'drafts' : 'scheduled posts'}.`
            : `Checked ${parsed?.rows ?? 0} rows. Nothing was written.`,
        );
      } catch (error) {
        const message = apiErrorMessage(error);
        setRefusal({ headline: rejectionHeadline(message) || message, rows: rejectedRows(message) });
        setAnnouncement('This file was refused. Nothing was imported.');
      } finally {
        setBusy(null);
      }
    },
    [csv, chosen, chosenPlatforms, declarationsIncomplete, schedule, timezone, declarations, minted, workspaceId],
  );

  const created = report !== null && createdAnything(report);
  const ready = csv !== '' && fileError === null && chosen.length > 0 && !declarationsIncomplete;

  return (
    <section className="lt-screen lt-import">
      <header className="lt-screen-head">
        <div>
          <h1>Import a spreadsheet</h1>
          <p>
            A CSV of captions, video URLs and times becomes a calendar in one go. Up to {IMPORT_MAX_ROWS} rows,{' '}
            {IMPORT_MAX_KIB} KB. It is all of the file or none of it: one bad row imports nothing and every bad row
            is named, so you fix the file rather than working out where it stopped.
          </p>
        </div>
      </header>

      <p aria-live="polite" className="lt-sr-only">
        {announcement}
      </p>

      {/* ── the file ─────────────────────────────────────────────── */}
      <section className="lt-panel lt-import-step" aria-labelledby={`${idPrefix}-file`}>
        <h2 id={`${idPrefix}-file`}>1. The file</h2>
        <p className="lt-note">
          Columns are <code>caption</code> and <code>videoUrl</code>, which every row needs, plus optional{' '}
          <code>scheduledTime</code> and <code>hashtags</code>. Order is free. A column we do not know is refused
          rather than ignored, so a heading nobody reads cannot be filled in {IMPORT_MAX_ROWS} times for nothing.
        </p>
        <div className="lt-cluster">
          <label className="lt-btn lt-btn-quiet" htmlFor={`${idPrefix}-picker`}>
            Choose a CSV
          </label>
          <input
            id={`${idPrefix}-picker`}
            type="file"
            accept=".csv,text/csv"
            className="lt-sr-only"
            onChange={onFile}
          />
          {fileName ? <span className="lt-cell-sub">{fileName}</span> : null}
        </div>
        <details className="lt-import-paste">
          <summary>Or paste it</summary>
          <textarea
            className="lt-input"
            rows={6}
            value={csv}
            onChange={onPaste}
            spellCheck={false}
            aria-label="The CSV, pasted"
            placeholder={TEMPLATE}
          />
        </details>
        {fileError ? (
          <p className="lt-error" role="alert">
            {fileError}
          </p>
        ) : null}
      </section>

      {/* ── where it goes ────────────────────────────────────────── */}
      <section className="lt-panel lt-import-step" aria-labelledby={`${idPrefix}-where`}>
        <h2 id={`${idPrefix}-where`}>2. Where every row publishes</h2>
        <p className="lt-note">
          One set of accounts for the whole file. A file names captions, dates and videos; two sets of accounts
          are two uploads.
        </p>
        {accountsError ? (
          <Failed error={accountsError} title="Those accounts did not load." />
        ) : accounts === null ? (
          <Loading label="Reading your connected accounts" rows={2} />
        ) : accounts.length === 0 ? (
          <p className="lt-note">
            No accounts are connected to this workspace yet. <a href="/app/accounts">Connect one</a> and come back.
          </p>
        ) : (
          <ul className="lt-chips lt-import-accounts">
            {accounts.map((account) => (
              <li key={account.id}>
                <label>
                  <input
                    type="checkbox"
                    checked={chosenIds.includes(account.id)}
                    onChange={(event) =>
                      setChosenIds((previous) =>
                        event.target.checked
                          ? [...previous, account.id]
                          : previous.filter((id) => id !== account.id),
                      )
                    }
                  />
                  {account.network && <NetworkMark network={account.network} />}
                  <span>{account.handle}</span>
                </label>
              </li>
            ))}
          </ul>
        )}
      </section>

      {/* ── when ─────────────────────────────────────────────────── */}
      <section className="lt-panel lt-import-step" aria-labelledby={`${idPrefix}-when`}>
        <h2 id={`${idPrefix}-when`}>3. When</h2>
        <label className="lt-field">
          <span>The timezone the times in your file are written in</span>
          <select className="lt-select" value={timezone} onChange={(event) => setTimezone(event.target.value)}>
            {knownTimeZones().map((zone) => (
              <option key={zone} value={zone}>
                {zone}
              </option>
            ))}
          </select>
        </label>
        <p className="lt-note">
          A time in a spreadsheet is a wall clock until somebody names the zone. Nothing is guessed: this is the
          zone every <code>scheduledTime</code> is read in and the zone the posts are stored in. A cell written as
          a full ISO 8601 instant carries its own offset and is read as itself.
        </p>

        <fieldset className="lt-field lt-import-mode">
          <legend>What happens when they land</legend>
          <label>
            <input
              type="radio"
              name={`${idPrefix}-schedule`}
              checked={schedule === 'draft'}
              onChange={() => setSchedule('draft')}
            />
            <span>
              <strong>Hold them as drafts.</strong> Nothing is queued and nothing goes out until you release each
              one. Rows without a time are fine.
            </span>
          </label>
          <label>
            <input
              type="radio"
              name={`${idPrefix}-schedule`}
              checked={schedule === 'scheduled'}
              onChange={() => setSchedule('scheduled')}
            />
            <span>
              <strong>Schedule them.</strong> Each row goes out at its own time, without anybody looking again.
              Every row must have a <code>scheduledTime</code>.
            </span>
          </label>
        </fieldset>
      </section>

      {/* ── declarations ─────────────────────────────────────────── */}
      {chosenPlatforms.length > 0 ? (
        <section className="lt-panel lt-import-step" aria-labelledby={`${idPrefix}-states`}>
          <h2 id={`${idPrefix}-states`}>4. What you are stating</h2>
          <p className="lt-note">
            One answer for the file. A declaration is about the account holder and how the video was made, and a
            file is one kind of content.
          </p>
          <DeclarationFields
            state={declarations}
            setState={setDeclarations}
            chosen={chosenPlatforms}
            idPrefix={`${idPrefix}-decl`}
            disabled={busy !== null}
            problem={problems.declarations ?? null}
            aiProblem={problems.aiGenerated ?? null}
            syntheticProblem={problems.containsSyntheticMedia ?? null}
          />
        </section>
      ) : null}

      {/* ── the two buttons ──────────────────────────────────────── */}
      <div className="lt-cluster lt-import-actions">
        <button className="lt-btn lt-btn-quiet" type="button" onClick={() => void send(true)} disabled={!ready || busy !== null}>
          {busy === 'validate' ? 'Checking…' : 'Check the file'}
        </button>
        <button
          type="button"
          className="lt-btn lt-btn-primary"
          onClick={() => void send(false)}
          disabled={!ready || busy !== null}
        >
          {busy === 'import' ? 'Importing…' : schedule === 'draft' ? `Import as drafts` : 'Import and schedule'}
        </button>
      </div>
      <p className="lt-note">
        Check first. A file can be wholly valid and wholly wrong: the commonest way to mis-schedule a quarter is a
        correct file read in the wrong zone, and every row of that file passes every check there is. Checking
        writes nothing and answers with the exact instant each row resolved to.
      </p>

      {/* ── what came back ───────────────────────────────────────── */}
      {refusal ? (
        <section className="lt-panel lt-import-result lt-import-refused" aria-labelledby={`${idPrefix}-refused`}>
          <h2 id={`${idPrefix}-refused`}>Nothing was imported</h2>
          <p>{refusal.headline}</p>
          {refusal.rows.length > 0 ? (
            <table className="lt-table">
              <caption>Every row that has to change. Fix them and upload the file again.</caption>
              <thead>
                <tr>
                  <th scope="col">Line</th>
                  <th scope="col">What is wrong with it</th>
                </tr>
              </thead>
              <tbody>
                {refusal.rows.map((row) => (
                  <tr key={`${row.line}-${row.reason}`}>
                    <th scope="row">{row.line}</th>
                    <td>{row.reason}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          ) : null}
        </section>
      ) : null}

      {report ? (
        <section className="lt-panel lt-import-result" aria-labelledby={`${idPrefix}-report`}>
          <h2 id={`${idPrefix}-report`}>
            {created
              ? report.schedule === 'draft'
                ? `${report.imported} posts imported, and every one of them is held`
                : `${report.imported} posts imported and scheduled`
              : `${report.rows} rows read. Nothing was written.`}
          </h2>
          <p>
            {created ? (
              report.schedule === 'draft' ? (
                <>
                  They are drafts: no publisher is queued for any of them and none will go out until you release
                  it. <a href="/app/posts?status=draft">Open them in Posts</a> to read them and publish.
                </>
              ) : (
                <>
                  Each one goes out at the time below, in {report.timezone}.{' '}
                  <a href="/app/calendar">Open the calendar</a>.
                </>
              )
            ) : (
              <>
                Times below are the exact instants these rows resolved to, read in {report.timezone}. If they are
                not the moments you meant, the zone above is what to change.
              </>
            )}
          </p>
          <table className="lt-table">
            <caption>
              {created ? 'Every row that became a post.' : 'Every row, and the instant it would publish at.'}
            </caption>
            <thead>
              <tr>
                <th scope="col">Line</th>
                <th scope="col">Publishes at (UTC)</th>
                {created ? <th scope="col">Post</th> : null}
              </tr>
            </thead>
            <tbody>
              {report.posts.map((row) => (
                <tr key={row.line}>
                  <th scope="row">{row.line}</th>
                  <td>{row.scheduledTime ?? 'No time, held until you release it'}</td>
                  {created ? (
                    <td>
                      {row.id ? <a href={`/app/posts?post=${row.id}`}>{row.status ?? 'draft'}</a> : 'Not created'}
                    </td>
                  ) : null}
                </tr>
              ))}
            </tbody>
          </table>
        </section>
      ) : null}
    </section>
  );
}
