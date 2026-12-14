/**
 * The team branding the review and report pages receive, and how those pages apply it.
 *
 * `poweredBy: false` means white label is on: the island adds `lt-white-label` to `<body>`, which
 * hides every `.lt-rv-brand-mark` (the Looptake wordmark and copy), and sets the accent colour.
 */
export interface PublicBranding {
  readonly name: string | null;
  readonly logoUrl: string | null;
  readonly accentColor: string | null;
  readonly supportEmail: string | null;
  readonly poweredBy: boolean;
}

export const LOOPTAKE_BRANDING: PublicBranding = {
  name: null,
  logoUrl: null,
  accentColor: null,
  supportEmail: null,
  poweredBy: true,
};

function text(source: unknown, key: string): string | null {
  if (typeof source !== 'object' || source === null) return null;
  const value = (source as Record<string, unknown>)[key];
  return typeof value === 'string' && value.length > 0 ? value : null;
}

const HEX = /^#[0-9a-fA-F]{6}$/;

/** Reads `branding` off a review or report payload. Missing means Looptake's own. */
export function readBranding(payload: unknown): PublicBranding {
  const source =
    typeof payload === 'object' && payload !== null
      ? (payload as Record<string, unknown>).branding
      : undefined;
  if (typeof source !== 'object' || source === null) return LOOPTAKE_BRANDING;
  const poweredBy = (source as Record<string, unknown>).poweredBy;
  const accent = text(source, 'accentColor');
  const logo = text(source, 'logoUrl');
  return {
    name: text(source, 'name'),
    // Only http(s) or a site path ever reaches an `src`.
    logoUrl: logo !== null && /^(https?:\/\/|\/(?!\/))/.test(logo) ? logo : null,
    accentColor: accent !== null && HEX.test(accent) ? accent : null,
    supportEmail: text(source, 'supportEmail'),
    poweredBy: poweredBy !== false,
  };
}

/** Applies the branding to the document. Browser only. */
export function applyBranding(branding: PublicBranding): void {
  const whiteLabel = !branding.poweredBy;
  document.body.classList.toggle('lt-white-label', whiteLabel);
  const root = document.documentElement.style;
  if (whiteLabel && branding.accentColor !== null) root.setProperty('--lt-accent', branding.accentColor);
  else root.removeProperty('--lt-accent');
}
