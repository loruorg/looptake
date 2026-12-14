/**
 * Bulk: a CSV of up to 100 prompts. Preview, check every row, create, then watch the batch.
 */
import { useEffect, useId, useRef, useState } from 'react';
import { API_V1, ApiError, apiErrorMessage, apiRequest, newIdempotencyKey } from '../../lib/api';
import { currentWorkspaceId } from '../../lib/workspace';
import { browserTimeZone } from '../../lib/posts';
import { csvColumn, parseCsv, rowErrors } from '../../lib/csv';
import { BROLL_CHOICES, batchBrollUsd, brollField, brollLabel, hasVoice } from '../../lib/broll';
import ShareNote from './ShareNote';
import { RunVerifyPrompt } from './VerifyPrompt';

const MAX_ROWS = 100;
const COLUMNS = 'prompt, length, format, schedule_at, accounts, voice, language, made_for_kids, broll';

interface PreviewRow {
  readonly line: number;
  readonly cells: Readonly<Record<string, string>>;
}

interface BatchVideo {
  readonly id: string;
  readonly line: number | null;
  readonly prompt: string;
  readonly status: string;
  readonly progress: number;
  readonly viralScore: number | null;
  readonly error: string | null;
}

interface Batch {
  readonly batchId: string;
  readonly total: number;
  readonly queued: number;
  readonly running: number;
  readonly ready: number;
  readonly failed: number;
  readonly progress: number;
  readonly done: boolean;
  readonly videos: readonly BatchVideo[];
}

function preview(text: string): { rows: PreviewRow[]; problem: string | null } {
  const records = parseCsv(text);
  const [header, ...data] = records;
  if (!header) return { rows: [], problem: null };
  const names = header.fields.map((f) => csvColumn(f));
  const unknown = header.fields.find((f, i) => f.trim() !== '' && names[i] === null);
  if (unknown !== undefined) return { rows: [], problem: `Unknown column: ${unknown.trim()}. Use ${COLUMNS}.` };
  if (!names.includes('prompt')) return { rows: [], problem: 'The first row must name a prompt column.' };
  if (data.length > MAX_ROWS) return { rows: [], problem: `${data.length} rows. The limit is ${MAX_ROWS}.` };
  return {
    rows: data.map((record) => ({
      line: record.line,
      cells: Object.fromEntries(
        names.flatMap((name, i) => (name ? [[name, (record.fields[i] ?? '').trim()]] : [])),
      ),
    })),
    problem: null,
  };
}

export default function CreateBulk() {
  const ids = useId();
  const [csv, setCsv] = useState('');
  const [errors, setErrors] = useState<Map<number, string>>(new Map());
  const [checked, setChecked] = useState(false);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const [batch, setBatch] = useState<Batch | null>(null);
  const [dragging, setDragging] = useState(false);
  const [broll, setBroll] = useState(0);
  const keyRef = useRef<string | null>(null);

  const { rows, problem } = preview(csv);
  const voiced = rows.some((row) => hasVoice(row.cells.voice));
  const brollHeld = batchBrollUsd(rows, voiced ? broll : 0);

  function load(text: string) {
    setCsv(text);
    setErrors(new Map());
    setChecked(false);
    setMessage(null);
    setBatch(null);
    keyRef.current = null;
  }

  async function readFile(file: File | undefined) {
    if (!file) return;
    if (file.size > 512 * 1024) {
      setMessage('The file is over 512 KB.');
      return;
    }
    load(await file.text());
  }

  async function send(validateOnly: boolean) {
    if (busy || rows.length === 0 || problem) return;
    setBusy(true);
    setMessage(null);
    const workspaceId = currentWorkspaceId();
    const body = {
      csv,
      timezone: browserTimeZone(),
      ...brollField(broll, voiced),
      ...(validateOnly ? { validateOnly: true } : {}),
      ...(workspaceId ? { workspaceId } : {}),
    };
    try {
      if (!validateOnly) keyRef.current ??= newIdempotencyKey();
      const result = await apiRequest<Batch & { valid?: boolean }>('POST', `${API_V1}/videos/bulk`, {
        body,
        idempotencyKey: validateOnly ? undefined : (keyRef.current ?? undefined),
      });
      setErrors(new Map());
      if (validateOnly) {
        setChecked(true);
        setMessage(`All ${rows.length} rows are valid.`);
      } else {
        keyRef.current = null;
        setBatch(result);
      }
    } catch (cause) {
      if (cause instanceof ApiError && cause.type === 'invalid_input') {
        const found = rowErrors(cause.message);
        setErrors(found);
        setMessage(found.size > 0 ? `${found.size} rows need a fix. Nothing was created.` : cause.message);
      } else {
        setMessage(apiErrorMessage(cause));
      }
    } finally {
      setBusy(false);
    }
  }

  // Poll the batch until every row is done.
  useEffect(() => {
    if (!batch || batch.done) return;
    const controller = new AbortController();
    const timer = window.setTimeout(() => {
      apiRequest<Batch>('GET', `${API_V1}/videos/bulk/${batch.batchId}`, { signal: controller.signal }).then(
        setBatch,
        (cause: unknown) => {
          if (cause instanceof DOMException && cause.name === 'AbortError') return;
          setBatch({ ...batch });
        },
      );
    }, 3000);
    return () => {
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [batch]);

  const mood = batch ? (batch.done ? (batch.failed === batch.total ? 'sad' : 'happy') : 'work') : errors.size > 0 ? 'sad' : 'idle';

  return (
    <div className="lt-create-bulk">
      <section className="lt-panel lt-create-form">
        <label
          className="lt-create-drop"
          data-dragging={dragging}
          htmlFor={`${ids}-file`}
          onDragOver={(event) => {
            event.preventDefault();
            setDragging(true);
          }}
          onDragLeave={() => setDragging(false)}
          onDrop={(event) => {
            event.preventDefault();
            setDragging(false);
            void readFile(event.dataTransfer.files[0]);
          }}
        >
          <lt-blob mood={mood} size={64} aria-hidden={true} />
          <span>
            <strong>Drop a CSV here</strong> or choose a file. Up to {MAX_ROWS} rows.
          </span>
          <span className="lt-dim lt-create-columns">Columns: {COLUMNS}</span>
          <input
            id={`${ids}-file`}
            type="file"
            accept=".csv,text/csv"
            className="lt-sr-only"
            onChange={(event) => void readFile(event.target.files?.[0])}
          />
        </label>

        <label className="lt-label" htmlFor={`${ids}-csv`}>
          Or paste it
        </label>
        <textarea
          id={`${ids}-csv`}
          className="lt-input lt-mono"
          rows={4}
          placeholder={'prompt,length,schedule_at,accounts\n"Three tips for new runners",30s,2026-11-02 09:00,tiktok'}
          value={csv}
          onChange={(event) => load(event.target.value)}
        />

        <RunVerifyPrompt />
        {problem && (
          <p className="lt-error" role="alert">
            {problem}
          </p>
        )}
        {message && (
          <p className={errors.size > 0 ? 'lt-error' : 'lt-dim'} role="status">
            {message}
          </p>
        )}

        <div className="lt-create-selects">
          <label className="lt-field">
            <span className="lt-label">B-roll per voiced row</span>
            <select
              className="lt-select"
              value={voiced ? broll : 0}
              disabled={!voiced}
              onChange={(event) => {
                setBroll(Number(event.target.value));
                // A different body needs a different idempotency key.
                keyRef.current = null;
              }}
            >
              {BROLL_CHOICES.map((count) => (
                <option key={count} value={count}>
                  {brollLabel(count)}
                </option>
              ))}
            </select>
            {!voiced && <span className="lt-field-hint lt-dim">Needs a voice column.</span>}
          </label>
        </div>
        {brollHeld > 0 && (
          <p className="lt-dim lt-create-cost">B-roll holds <ShareNote items={[{ model: 'broll', tier: '*', usd: brollHeld }]} />. Cutaways not used are released.</p>
        )}

        <div className="lt-create-actions">
          <button
            className="lt-btn lt-btn-quiet"
            type="button"
            disabled={rows.length === 0 || Boolean(problem) || busy}
            onClick={() => void send(true)}
          >
            Check rows
          </button>
          <button
            className="lt-btn lt-btn-primary"
            type="button"
            aria-busy={busy}
            disabled={rows.length === 0 || Boolean(problem) || busy || batch !== null}
            onClick={() => void send(false)}
          >
            {busy ? 'Working' : `Create ${rows.length || ''} videos`.replace('  ', ' ')}
          </button>
        </div>
        <p className="lt-dim lt-create-cost">Each row costs the same as one video. Times without an offset use your time zone.</p>
      </section>

      {batch && (
        <section className="lt-panel lt-create-progress">
          <lt-blob mood={mood} size={96} aria-hidden={true} />
          <div>
            <h2>{batch.done ? 'Batch finished' : 'Making your videos'}</h2>
            <p className="lt-dim">
              {batch.ready} ready, {batch.running} running, {batch.queued} queued, {batch.failed} failed
            </p>
            <div className="lt-meter-track lt-create-meter" aria-hidden="true">
              <span className="lt-meter-fill" style={{ width: `${batch.progress}%` }} />
            </div>
          </div>
        </section>
      )}

      {rows.length > 0 && !problem && (
        <section className="lt-panel lt-create-table-wrap">
          <table className="lt-create-table">
            <thead>
              <tr>
                <th scope="col">Line</th>
                <th scope="col">Prompt</th>
                <th scope="col">Length</th>
                <th scope="col">Schedule</th>
                <th scope="col">Accounts</th>
                <th scope="col">Status</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((row) => {
                const error = errors.get(row.line);
                const video = batch?.videos.find((v) => v.line === row.line);
                return (
                  <tr key={row.line} data-state={error ? 'error' : video?.status ?? (checked ? 'ok' : 'new')}>
                    <td className="lt-mono">{row.line}</td>
                    <td>{row.cells.prompt || <span className="lt-dim">empty</span>}</td>
                    <td className="lt-mono">{row.cells.length || '30s'}</td>
                    <td className="lt-mono">{row.cells.schedule_at || 'None'}</td>
                    <td>{row.cells.accounts || 'None'}</td>
                    <td>
                      {error
                        ? error
                        : video
                          ? video.status === 'ready'
                            ? `Ready${video.viralScore !== null ? `, score ${video.viralScore}` : ''}`
                            : video.status === 'failed'
                              ? (video.error ?? 'Failed')
                              : `${video.status} ${video.progress}%`
                          : checked
                            ? 'OK'
                            : 'Not checked'}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </section>
      )}
    </div>
  );
}
