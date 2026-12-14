/**
 * Product avatar, in two steps the Lab already runs. Step 1 makes a photo of a person holding a
 * product, from a portrait and a product picture, on an image model that takes both. The person
 * approves a take or runs the step again. Step 2 lip-syncs the approved photo to a script, voiced
 * first, or to a recording. Run runs the open step; both prices show here before either runs.
 */
import { useId } from 'react';
import { rate } from '../../../lib/catalog';
import { formatCost } from '../../../lib/cost';
import type { RunEstimate } from '../../../lib/director';
import { eligible } from '../../../lib/director';
import type { LabRun, Reference } from '../../../lib/lab';
import type { ProductFields, ProductState, ProductStep, SpeechTake } from '../../../lib/lips';
import {
  LIP_MODELS,
  MAX_PRODUCT_NOTE,
  PHOTO_MODELS,
  PRODUCT_FRAMES,
  approvePhoto,
  audioLength,
  photoEstimate,
  photoSettings,
  productPrompt,
  talkEstimate,
} from '../../../lib/lips';
import { LoopMark } from '../ScreenState.tsx';
import SpokenAudio from './SpokenAudio';
import { PictureField, shows } from './ToolParts';
import { MODELS_BY_ID, clock, safeHref } from './shared';

/** `$0.04`, or `~$0.35` when the receipt decides. */
function price(...estimates: readonly RunEstimate[]): string {
  const usd = estimates.reduce((sum, entry) => sum + entry.usd, 0);
  return `${estimates.some((entry) => entry.estimate) ? '~' : ''}${formatCost(usd)}`;
}

const STEPS: readonly { readonly id: ProductStep; readonly n: number; readonly label: string; readonly summary: string }[] = [
  { id: 'photo', n: 1, label: 'Photo', summary: 'A person holding your product, made from two pictures.' },
  { id: 'talk', n: 2, label: 'Talk', summary: 'The approved photo speaks a script or a recording.' },
];

/** One photo take: the image, or its progress, and Approve. */
function PhotoTake({
  run,
  now,
  approved,
  onApprove,
}: {
  readonly run: LabRun | undefined;
  readonly now: number;
  readonly approved: string | null;
  readonly onApprove: (url: string) => void;
}) {
  const item = run?.items[0];
  const output = item?.outputs.find((entry) => entry.kind === 'image') ?? null;
  const status = item?.status ?? run?.status ?? 'queued';
  const started = Date.parse(item?.startedAt ?? run?.createdAt ?? '');
  const on = output !== null && output.url === approved;
  const href = output ? safeHref(output.url) : null;

  return (
    <li className="lt-product-take" data-status={status} data-on={on || undefined}>
      <div className="lt-product-take-frame">
        {output && shows(output.url) ? (
          <img src={output.url} alt="A product photo take" width={output.width ?? 576} height={output.height ?? 1024} loading="lazy" />
        ) : output && href ? (
          <a className="lt-faint lt-label" href={href} target="_blank" rel="noopener noreferrer">
            Open the photo
          </a>
        ) : status === 'failed' ? (
          <span className="lt-faint lt-label">The photo failed. Nothing was charged.</span>
        ) : (
          <span className="lt-label lt-dim">
            <LoopMark /> {status === 'running' && Number.isFinite(started) ? <span className="lt-num">{clock(now - started)}</span> : 'Queued'}
          </span>
        )}
      </div>
      {status === 'failed' && item?.error && <p className="lt-lab-cell-error lt-label">{item.error}</p>}
      {output && (
        <button
          type="button"
          className={on ? 'lt-btn lt-btn-primary lt-btn-sm' : 'lt-btn lt-btn-quiet lt-btn-sm'}
          aria-pressed={on}
          onClick={() => onApprove(output.url)}
        >
          {on ? 'Approved' : 'Approve'}
        </button>
      )}
    </li>
  );
}

interface Props {
  readonly state: ProductState;
  readonly onState: (next: ProductState) => void;
  readonly runs: Readonly<Record<string, LabRun>>;
  readonly now: number;
  /** Saved references with a picture: characters for the portrait, props for the product. */
  readonly references: readonly Reference[];
  /** Speech takes the Lab shows, offered as the recording. */
  readonly takes: readonly SpeechTake[];
  /** The workspace an upload goes to: the Lab's own. */
  readonly workspaceId: string | null;
}

export default function ProductAvatarPanel({ state, onState, runs, now, references, takes, workspaceId }: Props) {
  const ids = useId();
  const { fields } = state;
  const onFields = (patch: Partial<ProductFields>) => onState({ ...state, fields: { ...fields, ...patch } });
  const photo = photoEstimate(fields);
  const talk = talkEstimate(fields);
  const settings = photoSettings(fields);
  const lipModel = MODELS_BY_ID.get(fields.lipModel) ?? null;
  const lipRate = lipModel ? formatCost(rate(lipModel, Object.keys(lipModel.price.rates)[0] ?? '*')) : null;
  const spoken = audioLength(fields.audio);
  // Until the audio has a length, step 2 shows its rate a second, not a guess.
  const talkPrice = spoken === null ? (lipRate === null ? '' : `${lipRate}/s`) : price(talk);

  return (
    <section className="lt-panel lt-lab-panel lt-tool" data-tool="product" aria-labelledby={`${ids}-head`}>
      <div className="lt-section-head">
        <h2 id={`${ids}-head`}>Product avatar</h2>
        <p className="lt-dim">A photo of a person with your product, then that photo speaks.</p>
      </div>

      <fieldset className="lt-lab-tasks lt-product-steps">
        <legend className="lt-sr-only">Step Run runs</legend>
        {STEPS.map((entry) => (
          <label key={entry.id} className="lt-lab-task" data-on={state.step === entry.id}>
            <input
              type="radio"
              name={`${ids}-step`}
              checked={state.step === entry.id}
              onChange={() => onState({ ...state, step: entry.id })}
            />
            <span className="lt-lab-task-name">
              <span className="lt-tool-step-n">{entry.n}</span> {entry.label}
              <span className="lt-num lt-product-price">{entry.id === 'photo' ? price(photo) : talkPrice}</span>
            </span>
            <span className="lt-lab-task-summary lt-dim">{entry.summary}</span>
          </label>
        ))}
      </fieldset>
      <p className="lt-field-hint lt-faint">
        Run runs the open step.{' '}
        {spoken === null ? (
          <>
            The photo is <span className="lt-num">{price(photo)}</span>; the talking clip is priced per second of audio.
          </>
        ) : (
          <>
            Both steps: <span className="lt-num">{price(photo, talk)}</span>.
          </>
        )}{' '}
        Each is billed at its final price.
      </p>

      <div className="lt-product-grid">
        <div className="lt-product-fields">
          {state.step === 'photo' ? (
            <>
              <PictureField
                id={`${ids}-portrait`}
                label="Portrait"
                hint="One person, face in view. A saved character works."
                value={fields.portrait}
                onChange={(portrait) => onFields({ portrait })}
                picks={references.filter((entry) => entry.kind === 'character')}
                workspaceId={workspaceId}
              />
              <PictureField
                id={`${ids}-product`}
                label="Product"
                hint="The product alone, label to the camera, on a plain background."
                value={fields.product}
                onChange={(product) => onFields({ product })}
                picks={references.filter((entry) => entry.kind === 'prop')}
                workspaceId={workspaceId}
              />
              <div className="lt-field">
                <label htmlFor={`${ids}-note`}>
                  Note <span className="lt-faint">optional</span>
                </label>
                <input
                  id={`${ids}-note`}
                  className="lt-input"
                  maxLength={MAX_PRODUCT_NOTE}
                  placeholder="In a bright kitchen, smiling"
                  value={fields.note}
                  onChange={(event) => onFields({ note: event.target.value })}
                />
              </div>
              <div className="lt-product-row">
                <div className="lt-field">
                  <label htmlFor={`${ids}-model`}>Image model</label>
                  <select
                    id={`${ids}-model`}
                    className="lt-select"
                    value={fields.imageModel}
                    onChange={(event) => onFields({ imageModel: event.target.value })}
                  >
                    {PHOTO_MODELS.filter((model) => eligible(model, settings) === null || model.id === fields.imageModel).map((model) => (
                      <option key={model.id} value={model.id}>
                        {model.name} · {price(photoEstimate({ ...fields, imageModel: model.id }))}
                      </option>
                    ))}
                  </select>
                </div>
                <fieldset className="lt-field">
                  <legend>Frame</legend>
                  <div className="lt-lab-chips">
                    {PRODUCT_FRAMES.map((frame) => (
                      <label key={frame} className="lt-lab-chip" data-on={fields.frame === frame}>
                        <input type="radio" name={`${ids}-frame`} checked={fields.frame === frame} onChange={() => onFields({ frame })} />
                        <span className="lt-num">{frame}</span>
                      </label>
                    ))}
                  </div>
                </fieldset>
              </div>
              <p className="lt-field-hint lt-faint">
                One photo: <span className="lt-num">{price(photo)}</span>. Not right? Run again for another take.
              </p>
              <details className="lt-lab-preview">
                <summary>Prompt</summary>
                <pre className="lt-mono">{productPrompt(fields.note)}</pre>
              </details>
            </>
          ) : (
            <>
              <div className="lt-product-approved">
                <span className="lt-tool-thumb" data-empty={state.approved === null || !shows(state.approved)} aria-hidden="true">
                  {state.approved !== null && shows(state.approved) && <img src={state.approved} alt="" width={96} height={96} />}
                </span>
                <p className="lt-field-hint lt-faint">
                  {state.approved === null ? 'Approve a photo in step 1 first.' : 'The approved photo. Step 1 makes another.'}
                </p>
              </div>
              <p className="lt-lips-limit">
                The head and face move with the speech, and the hands and the product can move too. A label or small
                text on the product may blur while they talk. The background comes from the photo.
              </p>
              <SpokenAudio
                id={`${ids}-audio`}
                legend="What they say"
                audio={fields.audio}
                onAudio={(audio) => onFields({ audio })}
                takes={takes}
                workspaceId={workspaceId}
              />
              {LIP_MODELS.length > 1 && (
                <div className="lt-field">
                  <label htmlFor={`${ids}-lip`}>Lip-sync model</label>
                  <select id={`${ids}-lip`} className="lt-select" value={fields.lipModel} onChange={(event) => onFields({ lipModel: event.target.value })}>
                    {LIP_MODELS.map((model) => (
                      <option key={model.id} value={model.id}>
                        {model.name}
                      </option>
                    ))}
                  </select>
                </div>
              )}
              <p className="lt-field-hint lt-faint">
                {lipModel && lipRate !== null && `${lipModel.name}, ${lipRate} a second. `}
                {spoken === null ? (
                  'The clip is as long as the audio, in the photo’s frame.'
                ) : (
                  <>
                    About <span className="lt-num">{spoken}</span> s of audio: <span className="lt-num">{price(talk)}</span>. The
                    clip is as long as the audio, in the photo’s frame.
                  </>
                )}
              </p>
            </>
          )}
        </div>

        <div className="lt-product-takes" aria-live="polite">
          <h3 className="lt-lab-subhead">Photos</h3>
          {state.photos.length === 0 ? (
            <div className="lt-product-take-frame lt-product-empty">
              <span className="lt-label lt-dim">Takes from step 1 land here. Approve one to make it talk.</span>
            </div>
          ) : (
            <ul className="lt-product-take-list">
              {state.photos.map((runId) => (
                <PhotoTake key={runId} run={runs[runId]} now={now} approved={state.approved} onApprove={(url) => onState(approvePhoto(state, url))} />
              ))}
            </ul>
          )}
        </div>
      </div>
    </section>
  );
}
