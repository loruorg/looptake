/**
 * Visibility and destination for a post's ViceVox accounts. A choice is offered only when every
 * chosen network accepts it.
 */
import { useId } from 'react';
import type { CopyDraft, Visibility } from '../../lib/perPlatform';

const VISIBILITIES: readonly Visibility[] = ['public', 'followers', 'private', 'unlisted'];
const NAMES: Readonly<Record<Visibility, string>> = {
  public: 'Public',
  followers: 'Followers or friends',
  private: 'Only me',
  unlisted: 'Unlisted',
};

function accepts(platform: string, value: Visibility): boolean {
  if (value === 'public') return true;
  switch (platform) {
    case 'tiktok': return value !== 'unlisted';
    case 'youtube': return value !== 'followers';
    case 'linkedin': return value === 'followers';
    case 'mastodon': return value === 'followers' || value === 'unlisted';
    default: return false;
  }
}

/** Networks that take a page, board, channel or community, and the two that need one. */
const DESTINATION_NETWORKS = ['facebook', 'linkedin', 'pinterest', 'reddit', 'discord'];
const DESTINATION_REQUIRED = ['reddit', 'discord'];

export default function PublicationFields({
  networks, draft, onChange,
}: {
  /** The ViceVox networks of the chosen accounts, such as `tiktok` or `linkedin`. */
  readonly networks: readonly string[];
  readonly draft: CopyDraft;
  readonly onChange: (change: Pick<CopyDraft, 'visibility' | 'destination'>) => void;
}) {
  const id = useId();
  const choices = VISIBILITIES.filter((value) => networks.every((network) => accepts(network, value)));
  const acceptsDestination = networks.every((network) => DESTINATION_NETWORKS.includes(network));
  const needsDestination = networks.some((network) => DESTINATION_REQUIRED.includes(network));

  return (
    <>
      {choices.length > 1 && (
        <div className="lt-field">
          <label htmlFor={`${id}-visibility`}>Visibility</label>
          <select
            className="lt-input"
            id={`${id}-visibility`}
            value={draft.visibility ?? 'public'}
            onChange={(event) => {
              const visibility = choices.find((value) => value === event.target.value);
              if (visibility) onChange({ visibility });
            }}
          >
            {choices.map((value) => <option value={value} key={value}>{NAMES[value]}</option>)}
          </select>
        </div>
      )}
      {acceptsDestination && (
        <div className="lt-field">
          <label htmlFor={`${id}-destination`}>ViceVox destination {needsDestination ? null : '(optional)'}</label>
          <input className="lt-input" id={`${id}-destination`} value={draft.destination ?? ''}
            onChange={(event) => onChange({ destination: event.target.value })}
            aria-required={needsDestination}
            placeholder="Page, board, channel or community" />
        </div>
      )}
    </>
  );
}
