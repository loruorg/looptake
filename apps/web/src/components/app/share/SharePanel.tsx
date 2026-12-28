/**
 * A take's or an asset's public link: make it, copy it or its embed code, change the title and
 * whether the page shows the prompt, and revoke it. `SharePanel` sits in a screen; `ShareButton`
 * opens it in a dialog. Revoking ends the link at once; sharing again makes a new one.
 */
import { useEffect, useId, useRef, useState } from 'react';
import { apiErrorMessage } from '../../../lib/api';
import type { ShareLink, ShareTarget } from '../../../lib/shareLinks';
import { MAX_SHARE_TITLE, getEmbedCode, getShareLink, putShareLink, revokeShareLink } from '../../../lib/shareLinks';
import { toast } from '../../../lib/toast';
import Icon from '../Icon';
import { useLoad } from '../useLoad';
import './SharePanel.css';

interface Props {
  readonly target: ShareTarget;
  /** Whether there is a prompt the page could show: a take, or an asset made in the Lab. */
  readonly prompts: boolean;
}

async function copy(text: string, what: string) {
  try {
    await navigator.clipboard.writeText(text);
    toast(`${what} copied.`, 'good');
  } catch {
    toast('The browser did not allow copying. Select the text and copy it.', 'bad');
  }
}

export function SharePanel({ target, prompts }: Props) {
  const ids = useId();
  const loaded = useLoad((signal) => getShareLink(target, signal), [target.kind, target.id]);
  const [link, setLink] = useState<ShareLink | null>(null);
  const [title, setTitle] = useState('');
  const [busy, setBusy] = useState(false);
  // The title is in the code, so a new title loads it again.
  const embed = useLoad((signal) => (link ? getEmbedCode(link, signal) : Promise.resolve(null)), [link?.url, link?.title]);

  useEffect(() => {
    setLink(loaded.data);
    setTitle(loaded.data?.title ?? '');
  }, [loaded.data]);

  async function send(change: () => Promise<ShareLink | null>) {
    if (busy) return;
    setBusy(true);
    try {
      const next = await change();
      setLink(next);
      setTitle(next?.title ?? '');
    } catch (cause) {
      toast(apiErrorMessage(cause), 'bad');
    } finally {
      setBusy(false);
    }
  }

  if (loaded.data === null && loaded.pending) return <p className="lt-label lt-dim">Loading the link</p>;
  if (loaded.error != null && loaded.data === null) {
    return (
      <p className="lt-error" role="alert">
        {apiErrorMessage(loaded.error)}{' '}
        <button type="button" className="lt-btn lt-btn-ghost lt-btn-sm" onClick={loaded.reload}>
          Try again
        </button>
      </p>
    );
  }

  if (link === null) {
    return (
      <div className="lt-share-panel">
        <p>Anyone with the link sees this file, its title and its model. They see nothing else in the workspace.</p>
        <button type="button" className="lt-btn lt-btn-primary lt-btn-sm" aria-busy={busy} onClick={() => void send(() => putShareLink(target, {}))}>
          <Icon name="link" size={14} />
          Make a link
        </button>
      </div>
    );
  }

  const trimmed = title.trim();
  return (
    <div className="lt-share-panel">
      <div className="lt-share-row">
        <input className="lt-input" readOnly value={link.url} aria-label="Public link" onFocus={(event) => event.currentTarget.select()} />
        <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" onClick={() => void copy(link.url, 'Link')}>
          Copy link
        </button>
        <button
          type="button"
          className="lt-btn lt-btn-quiet lt-btn-sm"
          disabled={embed.pending || embed.data === null}
          aria-busy={embed.pending}
          onClick={() => {
            if (embed.data) void copy(embed.data, 'Embed code');
          }}
        >
          Copy embed code
        </button>
      </div>
      {embed.error != null && (
        <p className="lt-error" role="alert">
          {apiErrorMessage(embed.error)}{' '}
          <button type="button" className="lt-btn lt-btn-ghost lt-btn-sm" onClick={embed.reload}>
            Try again
          </button>
        </p>
      )}
      <form
        className="lt-share-row"
        onSubmit={(event) => {
          event.preventDefault();
          if (trimmed && trimmed !== link.title) void send(() => putShareLink(target, { title: trimmed }));
        }}
      >
        <label className="lt-sr-only" htmlFor={`${ids}-title`}>
          Title on the page
        </label>
        <input id={`${ids}-title`} className="lt-input" value={title} maxLength={MAX_SHARE_TITLE} onChange={(event) => setTitle(event.target.value)} />
        <button type="submit" className="lt-btn lt-btn-quiet lt-btn-sm" disabled={!trimmed || trimmed === link.title} aria-busy={busy}>
          Save title
        </button>
      </form>
      {prompts && (
        <label className="lt-switch">
          <input
            type="checkbox"
            checked={link.showPrompt}
            disabled={busy}
            onChange={(event) => {
              const showPrompt = event.target.checked;
              void send(() => putShareLink(target, { showPrompt }));
            }}
          />
          <span className="lt-switch-track" aria-hidden="true" />
          Show the prompt on the page
        </label>
      )}
      <p className="lt-label lt-dim">Revoking stops the link and its embeds at once.</p>
      <button
        type="button"
        className="lt-btn lt-btn-ghost lt-btn-sm lt-share-revoke"
        aria-busy={busy}
        onClick={() =>
          void send(async () => {
            await revokeShareLink(target);
            return null;
          })
        }
      >
        Revoke link
      </button>
    </div>
  );
}

/** A Share button that opens the panel in a dialog. */
export function ShareButton({
  className = 'lt-btn lt-btn-ghost lt-btn-sm',
  iconOnly = false,
  ...props
}: Props & { readonly className?: string; readonly iconOnly?: boolean }) {
  const titleId = useId();
  const ref = useRef<HTMLDialogElement>(null);
  const [open, setOpen] = useState(false);

  useEffect(() => {
    const dialog = ref.current;
    if (open && dialog && !dialog.open) dialog.showModal();
  }, [open]);

  return (
    <>
      <button
        type="button"
        className={iconOnly ? 'lt-icon-btn' : className}
        aria-label={iconOnly ? 'Share' : undefined}
        onClick={() => setOpen(true)}
      >
        <Icon name="link" size={iconOnly ? 16 : 14} />
        {!iconOnly && 'Share'}
      </button>
      {open && (
        <dialog
          ref={ref}
          className="lt-dialog lt-share-dialog"
          aria-labelledby={titleId}
          onClose={() => setOpen(false)}
          onClick={(event) => {
            // A press on the backdrop lands on the dialog itself.
            if (event.target === event.currentTarget) event.currentTarget.close();
          }}
        >
          <header className="lt-share-dialog-head">
            <h2 id={titleId}>Public link</h2>
            <button type="button" className="lt-icon-btn" aria-label="Close" onClick={() => ref.current?.close()}>
              <Icon name="x" size={18} />
            </button>
          </header>
          <SharePanel {...props} />
        </dialog>
      )}
    </>
  );
}
