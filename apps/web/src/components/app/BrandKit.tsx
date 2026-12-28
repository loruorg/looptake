/**
 * The brand kit for one workspace: logo, colours, font, captions, voice, outro and watermark.
 *
 * Public v1 API. `PATCH` merges and `null` clears, so the form sends every field it shows and an
 * empty colour goes as null. Client and reviewer seats hold no `workspaces:write`, so they read.
 */
import { useEffect, useState } from 'react';
import type { FormEvent } from 'react';
import { API_V1, SESSION_API, apiRequest } from '../../lib/api';
import { seatCreates } from './seats';
import { currentWorkspaceId } from '../../lib/workspace';
import Confirm from './Confirm';
import { Empty, Failed, Loading } from './ScreenState';
import { useLoad } from './useLoad';
import { bool, rows, str } from './parse';
import { dateTimeLabel } from './format';

type Font = 'display' | 'body' | 'mono';
type Preset = 'karaoke' | 'block';
type Position = 'top' | 'middle' | 'bottom';

const FONTS: readonly { readonly id: Font; readonly label: string }[] = [
  { id: 'display', label: 'Bricolage Grotesque' },
  { id: 'body', label: 'Instrument Sans' },
  { id: 'mono', label: 'JetBrains Mono' },
];

const PRESETS: readonly { readonly id: Preset; readonly label: string }[] = [
  { id: 'karaoke', label: 'Karaoke, word by word' },
  { id: 'block', label: 'Block, line by line' },
];

const POSITIONS: readonly { readonly id: Position; readonly label: string }[] = [
  { id: 'top', label: 'Top' },
  { id: 'middle', label: 'Middle' },
  { id: 'bottom', label: 'Bottom' },
];

const HEX = /^#[0-9a-fA-F]{6}$/;

interface Kit {
  readonly logoAssetId: string;
  readonly primaryColor: string;
  readonly secondaryColor: string;
  readonly textColor: string;
  readonly font: Font;
  readonly preset: Preset;
  readonly fill: string;
  readonly stroke: string;
  readonly highlight: string;
  readonly position: Position;
  readonly voiceId: string;
  readonly outro: boolean;
  readonly outroText: string;
  readonly outroLogo: boolean;
  readonly watermark: boolean;
  readonly updatedAt: string | null;
}

interface Option {
  readonly id: string;
  readonly name: string;
}

function pick<T extends string>(value: string | null, allowed: readonly { readonly id: T }[], fallback: T): T {
  return allowed.find((entry) => entry.id === value)?.id ?? fallback;
}

function toKit(data: unknown): Kit {
  const captions = (data as Record<string, unknown> | null)?.captions ?? null;
  const outro = (data as Record<string, unknown> | null)?.outro ?? null;
  return {
    logoAssetId: str(data, 'logoAssetId') ?? '',
    primaryColor: str(data, 'primaryColor') ?? '',
    secondaryColor: str(data, 'secondaryColor') ?? '',
    textColor: str(data, 'textColor') ?? '',
    font: pick(str(data, 'font'), FONTS, 'display'),
    preset: pick(str(captions, 'preset'), PRESETS, 'karaoke'),
    fill: str(captions, 'fill') ?? '',
    stroke: str(captions, 'stroke') ?? '',
    highlight: str(captions, 'highlight') ?? '',
    position: pick(str(captions, 'position'), POSITIONS, 'bottom'),
    voiceId: str(data, 'voiceId') ?? '',
    outro: outro !== null,
    outroText: str(outro, 'text') ?? '',
    outroLogo: bool(outro, 'logo'),
    watermark: bool(data, 'watermark'),
    updatedAt: str(data, 'updatedAt'),
  };
}

function options(data: unknown): readonly Option[] {
  const out: Option[] = [];
  for (const item of rows(data)) {
    const id = str(item, 'id');
    if (id === null || str(item, 'archivedAt') !== null) continue;
    out.push({ id, name: str(item, 'name') ?? id });
  }
  return out;
}

function colourOrNull(value: string): string | null {
  const trimmed = value.trim();
  return trimmed.length > 0 ? trimmed : null;
}

interface ColorProps {
  readonly id: string;
  readonly label: string;
  readonly value: string;
  readonly onChange: (value: string) => void;
}

function ColorField({ id, label, value, onChange }: ColorProps) {
  const valid = HEX.test(value.trim());
  return (
    <div className="lt-field">
      <label htmlFor={id}>{label}</label>
      <div className="lt-color" data-empty={valid ? undefined : 'true'}>
        <input
          type="color"
          aria-label={`Pick ${label.toLowerCase()}`}
          value={valid ? value.trim() : '#000000'}
          onChange={(event) => onChange(event.target.value)}
        />
        <input
          id={id}
          className="lt-input"
          placeholder="Not set"
          maxLength={7}
          value={value}
          aria-invalid={value.trim().length > 0 && !valid ? true : undefined}
          onChange={(event) => onChange(event.target.value)}
        />
      </div>
    </div>
  );
}

function Swatch({ value }: { readonly value: string }) {
  if (!HEX.test(value)) return <>Not set</>;
  return (
    <span className="lt-swatch-row">
      <span className="lt-swatch" aria-hidden="true" style={{ background: value }} />
      <span className="lt-mono">{value}</span>
    </span>
  );
}

export default function BrandKit() {
  const workspaces = useLoad<readonly Option[]>(
    (signal) => apiRequest<unknown>('GET', `${API_V1}/workspaces`, { signal }).then(options),
    [],
  );
  const seat = useLoad<string | null>(
    (signal) =>
      apiRequest<unknown>('GET', `${SESSION_API}/team`, { signal }).then((data) => str(data, 'yourRole')),
    [],
  );

  const [selected, setSelected] = useState<string | null>(null);
  useEffect(() => {
    const list = workspaces.data;
    if (list === null || list.length === 0 || selected !== null) return;
    const fromUrl = currentWorkspaceId();
    setSelected(list.find((entry) => entry.id === fromUrl)?.id ?? list[0].id);
  }, [workspaces.data, selected]);

  const kit = useLoad<Kit | null>(
    (signal) =>
      selected === null
        ? Promise.resolve(null)
        : apiRequest<unknown>('GET', `${API_V1}/workspaces/${encodeURIComponent(selected)}/brand-kit`, {
            signal,
          }).then(toKit),
    [selected],
  );

  const logos = useLoad<readonly Option[]>(
    (signal) =>
      selected === null
        ? Promise.resolve([])
        : apiRequest<unknown>(
            'GET',
            `${API_V1}/assets?workspaceId=${encodeURIComponent(selected)}&kind=image&limit=100`,
            { signal },
          ).then(options),
    [selected],
  );

  const [draft, setDraft] = useState<Kit | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [said, setSaid] = useState('');
  const [confirmReset, setConfirmReset] = useState(false);
  const [resetting, setResetting] = useState(false);
  const [resetError, setResetError] = useState<unknown>(null);

  // A new workspace starts from its own stored kit.
  useEffect(() => {
    setDraft(null);
    setError(null);
    setProblem(null);
  }, [selected]);

  if (workspaces.error != null && workspaces.data === null) {
    return <Failed error={workspaces.error} onRetry={workspaces.reload} title="Workspaces could not load." />;
  }
  if (workspaces.data === null) return <Loading label="Loading workspaces" rows={3} />;
  if (workspaces.data.length === 0) {
    return (
      <Empty title="No workspaces yet" mascot="think" as="h2">
        Make a workspace first. <a href="/app/settings/workspaces">Go to workspaces</a>
      </Empty>
    );
  }

  // Unknown seats get the form; the API still refuses a write it does not allow.
  const canEdit = seatCreates(seat.data);
  const seatReading = seat.pending && seat.data === null;
  const value = draft ?? kit.data;
  const set = (patch: Partial<Kit>) => {
    if (value !== null) setDraft({ ...value, ...patch });
  };
  const logoName = (id: string) => logos.data?.find((entry) => entry.id === id)?.name ?? id;

  async function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (saving || value === null || selected === null) return;
    const colours = [
      value.primaryColor,
      value.secondaryColor,
      value.textColor,
      value.fill,
      value.stroke,
      value.highlight,
    ];
    if (colours.some((colour) => colour.trim().length > 0 && !HEX.test(colour.trim()))) {
      setProblem('Write each colour like #ff0066, or leave it empty.');
      return;
    }
    if (value.outro && value.outroText.trim().length === 0) {
      setProblem('Write the outro text, or turn the outro off.');
      return;
    }
    setProblem(null);
    setSaving(true);
    setError(null);
    try {
      const data = await apiRequest<unknown>(
        'PATCH',
        `${API_V1}/workspaces/${encodeURIComponent(selected)}/brand-kit`,
        {
          body: {
            logoAssetId: value.logoAssetId || null,
            primaryColor: colourOrNull(value.primaryColor),
            secondaryColor: colourOrNull(value.secondaryColor),
            textColor: colourOrNull(value.textColor),
            font: value.font,
            captions: {
              preset: value.preset,
              fill: colourOrNull(value.fill),
              stroke: colourOrNull(value.stroke),
              highlight: colourOrNull(value.highlight),
              position: value.position,
            },
            voiceId: value.voiceId.trim() || null,
            outro: value.outro ? { text: value.outroText.trim(), logo: value.outroLogo } : null,
            watermark: value.watermark,
          },
        },
      );
      setDraft(toKit(data));
      setSaid('Brand kit saved.');
    } catch (cause) {
      setError(cause);
    } finally {
      setSaving(false);
    }
  }

  async function reset() {
    if (selected === null) return;
    setResetting(true);
    setResetError(null);
    try {
      await apiRequest('DELETE', `${API_V1}/workspaces/${encodeURIComponent(selected)}/brand-kit`);
      setConfirmReset(false);
      setDraft(null);
      setSaid('Brand kit reset.');
      kit.reload();
    } catch (cause) {
      setResetError(cause);
    } finally {
      setResetting(false);
    }
  }

  return (
    <div className="lt-screen">
      <p className="lt-sr-only" role="status">
        {said}
      </p>

      <div className="lt-field lt-kit-picker">
        <label htmlFor="lt-kit-workspace">Workspace</label>
        <select
          id="lt-kit-workspace"
          className="lt-select"
          value={selected ?? ''}
          onChange={(event) => setSelected(event.target.value)}
        >
          {workspaces.data.map((workspace) => (
            <option key={workspace.id} value={workspace.id}>
              {workspace.name}
            </option>
          ))}
        </select>
      </div>

      {kit.error != null && kit.data === null ? (
        <Failed error={kit.error} onRetry={kit.reload} title="The brand kit could not load." />
      ) : value === null || seatReading ? (
        <Loading label="Loading the brand kit" rows={4} />
      ) : !canEdit ? (
        <section aria-labelledby="lt-kit-view" className="lt-panel">
          <h2 id="lt-kit-view">Brand kit</h2>
          <dl className="lt-kv lt-kit-view">
            <div>
              <dt>Logo</dt>
              <dd>{value.logoAssetId ? logoName(value.logoAssetId) : 'None'}</dd>
            </div>
            <div>
              <dt>Primary colour</dt>
              <dd><Swatch value={value.primaryColor} /></dd>
            </div>
            <div>
              <dt>Secondary colour</dt>
              <dd><Swatch value={value.secondaryColor} /></dd>
            </div>
            <div>
              <dt>Text colour</dt>
              <dd><Swatch value={value.textColor} /></dd>
            </div>
            <div>
              <dt>Font</dt>
              <dd>{FONTS.find((font) => font.id === value.font)?.label}</dd>
            </div>
            <div>
              <dt>Captions</dt>
              <dd>
                {PRESETS.find((preset) => preset.id === value.preset)?.label},{' '}
                {value.position}
              </dd>
            </div>
            <div>
              <dt>Outro</dt>
              <dd>{value.outro ? value.outroText : 'None'}</dd>
            </div>
            <div>
              <dt>Watermark</dt>
              <dd>{value.watermark ? 'On' : 'Off'}</dd>
            </div>
          </dl>
          <p className="lt-label lt-faint">Your role can view the brand kit but not change it.</p>
        </section>
      ) : (
        <form className="lt-stack" onSubmit={save} noValidate>
          <section aria-labelledby="lt-kit-look" className="lt-panel lt-stack">
            <h2 id="lt-kit-look">Look</h2>
            <div className="lt-field">
              <label htmlFor="lt-kit-logo">Logo</label>
              <select
                id="lt-kit-logo"
                className="lt-select"
                value={value.logoAssetId}
                onChange={(event) => set({ logoAssetId: event.target.value })}
                aria-describedby="lt-kit-logo-hint"
              >
                <option value="">No logo</option>
                {value.logoAssetId !== '' &&
                  !(logos.data ?? []).some((entry) => entry.id === value.logoAssetId) && (
                    <option value={value.logoAssetId}>Current logo</option>
                  )}
                {(logos.data ?? []).map((asset) => (
                  <option key={asset.id} value={asset.id}>
                    {asset.name}
                  </option>
                ))}
              </select>
              <p className="lt-field-hint lt-faint" id="lt-kit-logo-hint">
                An image from this workspace. <a href="/app/assets">Upload one in Assets</a>.
              </p>
            </div>
            <div className="lt-form-row">
              <ColorField id="lt-kit-primary" label="Primary colour" value={value.primaryColor} onChange={(v) => set({ primaryColor: v })} />
              <ColorField id="lt-kit-secondary" label="Secondary colour" value={value.secondaryColor} onChange={(v) => set({ secondaryColor: v })} />
              <ColorField id="lt-kit-text" label="Text colour" value={value.textColor} onChange={(v) => set({ textColor: v })} />
            </div>
            <div className="lt-field">
              <label htmlFor="lt-kit-font">Font</label>
              <select
                id="lt-kit-font"
                className="lt-select"
                value={value.font}
                onChange={(event) => set({ font: event.target.value as Font })}
              >
                {FONTS.map((font) => (
                  <option key={font.id} value={font.id}>
                    {font.label}
                  </option>
                ))}
              </select>
            </div>
          </section>

          <section aria-labelledby="lt-kit-captions" className="lt-panel lt-stack">
            <h2 id="lt-kit-captions">Captions</h2>
            <div className="lt-form-row">
              <div className="lt-field">
                <label htmlFor="lt-kit-preset">Style</label>
                <select
                  id="lt-kit-preset"
                  className="lt-select"
                  value={value.preset}
                  onChange={(event) => set({ preset: event.target.value as Preset })}
                >
                  {PRESETS.map((preset) => (
                    <option key={preset.id} value={preset.id}>
                      {preset.label}
                    </option>
                  ))}
                </select>
              </div>
              <div className="lt-field">
                <label htmlFor="lt-kit-position">Position</label>
                <select
                  id="lt-kit-position"
                  className="lt-select"
                  value={value.position}
                  onChange={(event) => set({ position: event.target.value as Position })}
                >
                  {POSITIONS.map((position) => (
                    <option key={position.id} value={position.id}>
                      {position.label}
                    </option>
                  ))}
                </select>
              </div>
            </div>
            <div className="lt-form-row">
              <ColorField id="lt-kit-fill" label="Fill" value={value.fill} onChange={(v) => set({ fill: v })} />
              <ColorField id="lt-kit-stroke" label="Stroke" value={value.stroke} onChange={(v) => set({ stroke: v })} />
              <ColorField id="lt-kit-highlight" label="Highlight" value={value.highlight} onChange={(v) => set({ highlight: v })} />
            </div>
          </section>

          <section aria-labelledby="lt-kit-voice" className="lt-panel lt-stack">
            <h2 id="lt-kit-voice">Voice and ending</h2>
            <div className="lt-field">
              <label htmlFor="lt-kit-voiceid">Voice ID</label>
              <input
                id="lt-kit-voiceid"
                className="lt-input"
                value={value.voiceId}
                placeholder="Default voice"
                onChange={(event) => set({ voiceId: event.target.value })}
              />
            </div>
            <label className="lt-choice">
              <input
                type="checkbox"
                checked={value.outro}
                onChange={(event) => set({ outro: event.target.checked })}
              />
              <span>
                <strong>Outro.</strong> A closing card at the end of each video.
              </span>
            </label>
            {value.outro && (
              <>
                <div className="lt-field">
                  <label htmlFor="lt-kit-outro">Outro text</label>
                  <input
                    id="lt-kit-outro"
                    className="lt-input"
                    maxLength={200}
                    value={value.outroText}
                    onChange={(event) => set({ outroText: event.target.value })}
                  />
                </div>
                <label className="lt-choice">
                  <input
                    type="checkbox"
                    checked={value.outroLogo}
                    onChange={(event) => set({ outroLogo: event.target.checked })}
                  />
                  <span>Show the logo on the outro</span>
                </label>
              </>
            )}
            <label className="lt-choice">
              <input
                type="checkbox"
                checked={value.watermark}
                onChange={(event) => set({ watermark: event.target.checked })}
              />
              <span>
                <strong>Watermark.</strong> The logo in a corner of every video.
              </span>
            </label>
          </section>

          {problem !== null && (
            <p className="lt-field-msg" role="alert">
              {problem}
            </p>
          )}
          {error != null && <Failed error={error} title="The brand kit was not saved." />}

          <div className="lt-cluster">
            <button type="submit" className="lt-btn lt-btn-primary" aria-busy={saving}>
              {saving ? 'Saving' : 'Save'}
            </button>
            <button
              type="button"
              className="lt-btn lt-btn-quiet"
              onClick={() => {
                setResetError(null);
                setConfirmReset(true);
              }}
            >
              Reset
            </button>
            {value.updatedAt !== null && (
              <span className="lt-label lt-faint">Saved {dateTimeLabel(value.updatedAt)}</span>
            )}
          </div>
        </form>
      )}

      <Confirm
        open={confirmReset}
        title="Reset the brand kit?"
        confirmLabel="Reset"
        busyLabel="Resetting"
        tone="danger"
        busy={resetting}
        error={resetError}
        onCancel={() => {
          if (resetting) return;
          setConfirmReset(false);
        }}
        onConfirm={() => void reset()}
      >
        <p>Every field goes back to the default for this workspace. Videos already made do not change.</p>
      </Confirm>
    </div>
  );
}
