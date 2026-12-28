/**
 * A take's own marks: a heart that likes it, and a download that records itself. Both send
 * `PATCH /lab/items/{id}` and hand the item the API answers to `onMarked`. The heart changes at
 * once and changes back if the API refuses; the download starts whatever the API answers.
 */
import { useState } from 'react';
import { apiErrorMessage } from '../../../lib/api';
import type { LabItem } from '../../../lib/lab';
import { markItem } from '../../../lib/lab';
import { toast } from '../../../lib/toast';
import Icon from '../Icon';
import './TakeMarks.css';

type Marked = (item: LabItem) => void;

export function LikeTake({
  item,
  onMarked,
  className = 'lt-btn lt-btn-ghost lt-btn-sm lt-take-like',
}: {
  readonly item: LabItem;
  readonly onMarked: Marked;
  readonly className?: string;
}) {
  const [busy, setBusy] = useState(false);
  return (
    <button
      type="button"
      className={className}
      aria-pressed={item.liked}
      aria-label={item.liked ? 'Unlike this take' : 'Like this take'}
      aria-busy={busy}
      onClick={async () => {
        if (busy) return;
        const liked = !item.liked;
        onMarked({ ...item, liked });
        setBusy(true);
        try {
          const saved = await markItem(item.id, { liked });
          if (saved) onMarked({ ...item, liked: saved.liked, downloadedAt: saved.downloadedAt });
        } catch (cause) {
          onMarked({ ...item, liked: !liked });
          toast(apiErrorMessage(cause), 'bad');
        } finally {
          setBusy(false);
        }
      }}
    >
      <Icon name="heart" size={16} />
    </button>
  );
}

/**
 * A link to the file that records the download as it starts. The request goes first; the link's
 * own action then opens the file, so a slow answer never holds the download back.
 */
export function DownloadTake({
  item,
  href,
  onMarked,
  className = 'lt-btn lt-btn-ghost lt-btn-sm',
  iconOnly = false,
}: {
  readonly item: LabItem;
  readonly href: string;
  readonly onMarked: Marked;
  readonly className?: string;
  readonly iconOnly?: boolean;
}) {
  return (
    <a
      className={iconOnly ? 'lt-icon-btn' : className}
      aria-label={iconOnly ? 'Download' : undefined}
      href={href}
      download
      target="_blank"
      rel="noopener noreferrer"
      onClick={() => {
        markItem(item.id, { downloaded: true }).then(
          (saved) => {
            if (saved) onMarked({ ...item, liked: saved.liked, downloadedAt: saved.downloadedAt });
          },
          // The file still downloads; the history just does not know.
          () => {},
        );
      }}
    >
      <Icon name="download" size={iconOnly ? 16 : 14} />
      {!iconOnly && 'Download'}
    </a>
  );
}
