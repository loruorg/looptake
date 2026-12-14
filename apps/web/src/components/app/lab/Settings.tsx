/**
 * Run settings: frame, duration, resolution or quality, sound, image count, seed and Draft. Each
 * one narrows the models that can take the job; the model list greys out the rest and says why.
 * Speech, voice change, dub, caption, re-sync and the clip and image tools have none of these: their
 * settings are in the panel that asks for the text, the recording, the clip or the picture.
 */
import { useId } from 'react';
import type { CSSProperties } from 'react';
import type { RunKind } from '../../../lib/director';
import { isClipTool, isImageTool, seedOk } from '../../../lib/director';
import type { LabSettings } from './shared';
import { DURATIONS, FRAMES, IMAGE_RESOLUTIONS, VIDEO_RESOLUTIONS, modelsOf } from './shared';

/** A frame drawn to scale inside a 1rem box: the longer side is the box. */
export function glyph(frame: string): CSSProperties {
  const [width, height] = frame.split(':').map(Number);
  if (!(width > 0 && height > 0)) return { width: '1rem', height: '1rem' };
  return width >= height
    ? { width: '1rem', height: `${(height / width).toFixed(3)}rem` }
    : { width: `${(width / height).toFixed(3)}rem`, height: '1rem' };
}

/** Kinds the API takes a seed for. */
const SEEDED: ReadonlySet<RunKind> = new Set<RunKind>(['image', 'video', 'edit', 'upscale', 'avatar', 'music']);

/** True when a kind has anything to set here. */
export function hasSettings(kind: RunKind): boolean {
  if (isClipTool(kind) || isImageTool(kind)) return false;
  return kind !== 'speech' && kind !== 'voice' && kind !== 'dub' && kind !== 'caption' && kind !== 'resync';
}

/** True when the API takes a seed for this kind. */
export function takesSeed(kind: RunKind): boolean {
  return SEEDED.has(kind);
}

interface Props {
  readonly kind: RunKind;
  readonly settings: LabSettings;
  readonly onChange: (patch: Partial<LabSettings>) => void;
}

export function Toggle({
  id,
  label,
  hint,
  checked,
  onChange,
}: {
  readonly id: string;
  readonly label: string;
  readonly hint: string;
  readonly checked: boolean;
  readonly onChange: (next: boolean) => void;
}) {
  return (
    <div className="lt-lab-toggle">
      <input
        id={id}
        type="checkbox"
        role="switch"
        checked={checked}
        aria-describedby={`${id}-hint`}
        onChange={(event) => onChange(event.target.checked)}
      />
      <label htmlFor={id}>{label}</label>
      <p className="lt-field-hint lt-faint" id={`${id}-hint`}>
        {hint}
      </p>
    </div>
  );
}

export default function Settings({ kind, settings, onChange }: Props) {
  const ids = useId();
  const models = modelsOf(kind);
  const frames = FRAMES.filter((frame) => models.some((model) => model.aspectRatios.includes(frame)));
  const portrait = kind === 'avatar' || kind === 'lipsync';
  const showFrames = (kind === 'image' || kind === 'video' || portrait) && frames.length > 0;
  const resolutions =
    kind === 'video' || kind === 'remix' || kind === 'faceswap'
      ? VIDEO_RESOLUTIONS.filter((tier) => models.some((model) => model.resolutions.includes(tier)))
      : kind === 'image'
        ? IMAGE_RESOLUTIONS
        : portrait
          ? (models[0]?.resolutions ?? [])
          : [];
  const durations = DURATIONS.filter((seconds) => models.some((model) => model.durations.includes(seconds)));
  const seedBad = !seedOk(settings.seed);

  return (
    <section className="lt-panel lt-lab-panel lt-lab-settings" aria-labelledby={`${ids}-head`}>
      <div className="lt-section-head">
        <h2 id={`${ids}-head`}>Settings</h2>
      </div>

      {showFrames && (
        <fieldset className="lt-field">
          <legend>Frame</legend>
          <div className="lt-lab-chips">
            {frames.map((frame) => (
              <label key={frame} className="lt-lab-chip lt-lab-chip-frame" data-on={settings.aspectRatio === frame}>
                <input
                  type="radio"
                  name={`${ids}-frame`}
                  checked={settings.aspectRatio === frame}
                  onChange={() => onChange({ aspectRatio: frame })}
                />
                <span className="lt-lab-ratio" aria-hidden="true">
                  <span style={glyph(frame)} />
                </span>
                <span className="lt-num">{frame}</span>
              </label>
            ))}
          </div>
        </fieldset>
      )}

      {kind === 'video' && durations.length > 0 && (
        <fieldset className="lt-field">
          <legend>Duration</legend>
          <div className="lt-lab-chips">
            {durations.map((seconds) => (
              <label key={seconds} className="lt-lab-chip" data-on={settings.seconds === seconds}>
                <input
                  type="radio"
                  name={`${ids}-seconds`}
                  checked={settings.seconds === seconds}
                  onChange={() => onChange({ seconds })}
                />
                <span className="lt-num">{seconds} s</span>
              </label>
            ))}
          </div>
        </fieldset>
      )}

      {kind === 'upscale' && (
        <fieldset className="lt-field">
          <legend>Upscale</legend>
          <div className="lt-lab-chips">
            {(
              [
                ['precise', 'Precise', 'Keeps every detail as it is.'],
                ['creative', 'Creative', 'Adds detail the source does not have.'],
              ] as const
            ).map(([value, label, summary]) => (
              <label key={value} className="lt-lab-chip" data-on={settings.upscaleMode === value} title={summary}>
                <input
                  type="radio"
                  name={`${ids}-upscale`}
                  checked={settings.upscaleMode === value}
                  onChange={() => onChange({ upscaleMode: value })}
                />
                {label}
              </label>
            ))}
          </div>
          <p className="lt-field-hint lt-faint">
            {settings.upscaleMode === 'precise' ? 'Keeps every detail as it is.' : 'Adds detail the source does not have.'}
          </p>
        </fieldset>
      )}

      <div className="lt-lab-settings-grid">
        {resolutions.length > 0 && (
          <div className="lt-field">
            <label htmlFor={`${ids}-res`}>Resolution</label>
            <select
              id={`${ids}-res`}
              className="lt-select"
              value={settings.resolution}
              onChange={(event) => onChange({ resolution: event.target.value })}
            >
              {!portrait && <option value="">Each model’s default</option>}
              {resolutions.map((tier) => (
                <option key={tier} value={tier}>
                  {tier}
                </option>
              ))}
            </select>
          </div>
        )}

        {kind === 'image' && (
          <div className="lt-field">
            <label htmlFor={`${ids}-quality`}>Quality</label>
            <select
              id={`${ids}-quality`}
              className="lt-select"
              value={settings.quality}
              aria-describedby={`${ids}-quality-hint`}
              onChange={(event) => onChange({ quality: event.target.value as LabSettings['quality'] })}
            >
              <option value="low">Low</option>
              <option value="medium">Medium</option>
              <option value="high">High</option>
            </select>
            <p className="lt-field-hint lt-faint" id={`${ids}-quality-hint`}>
              For models priced by quality.
            </p>
          </div>
        )}

        {kind === 'image' && (
          <div className="lt-field">
            <label htmlFor={`${ids}-count`}>Images</label>
            <select
              id={`${ids}-count`}
              className="lt-select"
              value={settings.count}
              onChange={(event) => onChange({ count: Number(event.target.value) })}
            >
              {[1, 2, 3, 4].map((count) => (
                <option key={count} value={count}>
                  {count}
                </option>
              ))}
            </select>
          </div>
        )}

        {takesSeed(kind) && (
          <div className="lt-field">
            <label htmlFor={`${ids}-seed`}>Seed</label>
            <input
              id={`${ids}-seed`}
              className="lt-input lt-mono"
              inputMode="numeric"
              placeholder="Random"
              value={settings.seed}
              aria-invalid={seedBad ? true : undefined}
              aria-describedby={`${ids}-seed-hint`}
              onChange={(event) => onChange({ seed: event.target.value })}
            />
            <p className={seedBad ? 'lt-field-msg' : 'lt-field-hint lt-faint'} id={`${ids}-seed-hint`}>
              {seedBad ? 'A whole number from 0 to 2147483647.' : 'The same seed and prompt give a close result.'}
            </p>
          </div>
        )}
      </div>

      {kind === 'video' && (
        <Toggle
          id={`${ids}-audio`}
          label="Sound"
          hint="Dialogue, effects and music in one pass. Silent models are greyed out when this is on."
          checked={settings.audio}
          onChange={(audio) => onChange({ audio })}
        />
      )}

      {(kind === 'video' || kind === 'image') && (
        <Toggle
          id={`${ids}-draft`}
          label="Draft"
          hint="Runs each model at its cheapest tier. Finish the take you keep at full quality later, and pay for the finish once."
          checked={settings.draft}
          onChange={(draft) => onChange({ draft })}
        />
      )}
    </section>
  );
}
