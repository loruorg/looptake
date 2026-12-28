/**
 * White label: the team's own name, logo and accent on review links, reports and invite email.
 *
 * `PATCH /team/branding` replaces every field, so the form always sends all of them. Admins and
 * owners edit; everyone else reads.
 */
import { useState } from 'react';
import type { FormEvent } from 'react';
import { SESSION_API, apiRequest } from '../../lib/api';
import { Failed, Loading } from './ScreenState';
import { useLoad } from './useLoad';
import { bool, str } from './parse';

interface Branding {
  readonly enabled: boolean;
  readonly allowed: boolean;
  readonly displayName: string;
  readonly logoUrl: string;
  readonly accentColor: string;
  readonly supportEmail: string;
  readonly customSubdomain: string;
}

interface Loaded {
  readonly branding: Branding;
  readonly canEdit: boolean;
}

const HEX = /^#[0-9a-fA-F]{6}$/;

function toBranding(data: unknown): Branding {
  return {
    enabled: bool(data, 'enabled'),
    allowed: bool(data, 'allowed'),
    displayName: str(data, 'displayName') ?? '',
    logoUrl: str(data, 'logoUrl') ?? '',
    accentColor: str(data, 'accentColor') ?? '',
    supportEmail: str(data, 'supportEmail') ?? '',
    customSubdomain: str(data, 'customSubdomain') ?? '',
  };
}

/** Empty text is sent as null so the server clears it. */
function orNull(value: string): string | null {
  const trimmed = value.trim();
  return trimmed.length > 0 ? trimmed : null;
}

export default function WhiteLabel() {
  const state = useLoad<Loaded>(
    async (signal) => {
      const [branding, team] = await Promise.all([
        apiRequest<unknown>('GET', `${SESSION_API}/team/branding`, { signal }),
        apiRequest<unknown>('GET', `${SESSION_API}/team`, { signal }),
      ]);
      const role = str(team, 'yourRole');
      return { branding: toBranding(branding), canEdit: role === 'owner' || role === 'admin' };
    },
    [],
  );

  const [draft, setDraft] = useState<Branding | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [said, setSaid] = useState('');

  if (state.error != null && state.data === null) {
    return <Failed error={state.error} onRetry={state.reload} title="White label could not load." />;
  }
  if (state.data === null) return <Loading label="Loading white label" rows={3} />;

  const { canEdit } = state.data;
  const value = draft ?? state.data.branding;
  const set = (patch: Partial<Branding>) => setDraft({ ...value, ...patch });

  async function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (saving) return;
    if (value.enabled && value.displayName.trim().length === 0) {
      setProblem('Add a display name before you turn white label on.');
      return;
    }
    if (value.accentColor.trim().length > 0 && !HEX.test(value.accentColor.trim())) {
      setProblem('Write the accent colour like #ff0066.');
      return;
    }
    setProblem(null);
    setSaving(true);
    setError(null);
    try {
      const data = await apiRequest<unknown>('PATCH', `${SESSION_API}/team/branding`, {
        body: {
          enabled: value.enabled,
          displayName: orNull(value.displayName),
          logoUrl: orNull(value.logoUrl),
          accentColor: orNull(value.accentColor),
          supportEmail: orNull(value.supportEmail),
          customSubdomain: orNull(value.customSubdomain),
        },
      });
      setDraft(toBranding(data));
      setSaid('White label saved.');
    } catch (cause) {
      setError(cause);
    } finally {
      setSaving(false);
    }
  }

  if (!value.allowed) {
    return (
      <div className="lt-note">
        <p>White label is not available to this team.</p>
      </div>
    );
  }

  if (!canEdit) {
    return (
      <div className="lt-panel">
        <dl className="lt-kv">
          <div>
            <dt>Status</dt>
            <dd>{value.enabled ? 'On' : 'Off'}</dd>
          </div>
          <div>
            <dt>Display name</dt>
            <dd>{value.displayName || 'Not set'}</dd>
          </div>
          <div>
            <dt>Support email</dt>
            <dd>{value.supportEmail || 'Not set'}</dd>
          </div>
        </dl>
        <p className="lt-label lt-faint">Only admins and owners can change this.</p>
      </div>
    );
  }

  const swatch = HEX.test(value.accentColor.trim()) ? value.accentColor.trim() : '#6c5cff';

  return (
    <form className="lt-panel lt-stack" onSubmit={save} noValidate>
      <p className="lt-sr-only" role="status">
        {said}
      </p>

      <label className="lt-choice">
        <input
          type="checkbox"
          checked={value.enabled}
          onChange={(event) => set({ enabled: event.target.checked })}
        />
        <span>
          <strong>Use my branding.</strong> Hides Looptake on review links, reports and invite email.
        </span>
      </label>

      <div className="lt-form-row">
        <div className="lt-field">
          <label htmlFor="lt-wl-name">Display name</label>
          <input
            id="lt-wl-name"
            className="lt-input"
            maxLength={80}
            value={value.displayName}
            onChange={(event) => set({ displayName: event.target.value })}
          />
        </div>
        <div className="lt-field">
          <label htmlFor="lt-wl-email">Support email</label>
          <input
            id="lt-wl-email"
            className="lt-input"
            type="email"
            value={value.supportEmail}
            onChange={(event) => set({ supportEmail: event.target.value })}
          />
        </div>
      </div>

      <div className="lt-form-row">
        <div className="lt-field">
          <label htmlFor="lt-wl-logo">Logo URL</label>
          <input
            id="lt-wl-logo"
            className="lt-input"
            type="url"
            inputMode="url"
            placeholder="https://"
            value={value.logoUrl}
            onChange={(event) => set({ logoUrl: event.target.value })}
          />
        </div>
        <div className="lt-field">
          <label htmlFor="lt-wl-accent">Accent colour</label>
          <div className="lt-color" data-empty={value.accentColor.trim() === '' ? 'true' : undefined}>
            <input
              type="color"
              aria-label="Pick the accent colour"
              value={swatch}
              onChange={(event) => set({ accentColor: event.target.value })}
            />
            <input
              id="lt-wl-accent"
              className="lt-input"
              placeholder="#ff0066"
              maxLength={7}
              value={value.accentColor}
              onChange={(event) => set({ accentColor: event.target.value })}
            />
          </div>
        </div>
      </div>

      <div className="lt-field">
        <label htmlFor="lt-wl-sub">Custom subdomain</label>
        <input
          id="lt-wl-sub"
          className="lt-input"
          value={value.customSubdomain}
          onChange={(event) => set({ customSubdomain: event.target.value })}
          aria-describedby="lt-wl-sub-hint"
        />
        <p className="lt-field-hint lt-faint" id="lt-wl-sub-hint">
          Optional. For example review.youragency.com.
        </p>
      </div>

      {problem !== null && (
        <p className="lt-field-msg" role="alert">
          {problem}
        </p>
      )}
      {error != null && <Failed error={error} title="White label was not saved." />}

      <div>
        <button type="submit" className="lt-btn lt-btn-primary" aria-busy={saving}>
          {saving ? 'Saving' : 'Save'}
        </button>
      </div>
    </form>
  );
}
