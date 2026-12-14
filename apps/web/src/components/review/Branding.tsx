/** The team's name and logo on a white-labelled page, or a "Powered by Looptake" line otherwise. */
import { useState } from 'react';
import type { PublicBranding } from '../../lib/branding';

export function BrandHeader({ branding }: { readonly branding: PublicBranding }) {
  const [logoFailed, setLogoFailed] = useState(false);
  if (branding.poweredBy || (branding.name === null && branding.logoUrl === null)) return null;
  return (
    <p className="lt-rv-brand">
      {branding.logoUrl !== null && !logoFailed && (
        <img
          src={branding.logoUrl}
          alt={branding.name === null ? 'Logo' : ''}
          height="32"
          onError={() => setLogoFailed(true)}
        />
      )}
      {branding.name !== null && <span>{branding.name}</span>}
    </p>
  );
}

export function PoweredBy({ branding }: { readonly branding: PublicBranding }) {
  if (!branding.poweredBy) {
    return branding.supportEmail !== null ? (
      <p className="lt-label lt-faint lt-powered">
        Questions? <a href={`mailto:${branding.supportEmail}`}>{branding.supportEmail}</a>
      </p>
    ) : null;
  }
  return (
    <p className="lt-label lt-faint lt-powered">
      Powered by <a href="/">Looptake</a>
    </p>
  );
}
