/**
 * The asset library: uploads, Lab outputs and imported files for one workspace.
 *
 * Upload with the drop zone, or add a file by URL. Browse as a grid (the slider sets the tile
 * size) or as a list; filter by kind, source, liked and date; search names and categories; page
 * through. A card opens a drawer with the preview, the facts, copy, download, "Use in" (a Lab tool
 * with the file filled in), rename, Turbo and delete. Cards and rows have "Use in" too. Liking is
 * optimistic and goes back on a refusal.
 *
 * Thumbnails only for URLs the CSP lets this page load (`displayable`); others show the kind.
 * Filters are sent to `GET /assets`, so a page is the workspace's answer, not a filter of rows on
 * screen. Next is offered while pages come back full; the client does not read the total.
 */
import { useCallback, useEffect, useId, useRef, useState } from 'react';
import type { CSSProperties, FormEvent, RefObject } from 'react';
import { API_V1, apiErrorMessage, apiRequest, needsAccount } from '../../lib/api';
import {
  ASSET_KINDS,
  ASSET_SOURCES,
  DATE_PRESETS,
  NO_QUERY,
  bytesLabel,
  deleteAsset,
  describeQuery,
  dimensionsLabel,
  downloadName,
  durationLabel,
  isFiltered,
  labTargetsFor,
  listAssets,
  pastelOf,
  patchAsset,
  sourceLabel,
  toAsset,
} from '../../lib/assets';
import type { AssetKind, AssetSource, DatePreset, LibraryAsset, LibraryQuery } from '../../lib/assets';
import { toast } from '../../lib/toast';
import { currentWorkspaceId } from '../../lib/workspace';
import { EMPTY_MEDIA } from '../../data/toolMedia';
import { dateLabel, dateTimeLabel } from './format';
import { displayable, reducedMotion, withCurrentWorkspace } from './media';
import { Empty, Failed, Loading } from './ScreenState';
import { useLoad } from './useLoad';
import Confirm from './Confirm';
import Dropzone from './Dropzone';
import Icon from './Icon';
import type { IconName } from './icons';
import UseIn from './lab/UseIn';
import { SharePanel } from './share/SharePanel';

/** Rows per page. Under the API's cap of 100, and a multiple of 2, 3, 4, 5 and 8 columns. */
const PAGE_SIZE = 40;

/** The tile slider, in pixels of minimum tile width. */
const TILE_MIN = 128;
const TILE_MAX = 288;
const TILE_DEFAULT = 192;

const VIEW_KEY = 'lt-assets-view';
const TILE_KEY = 'lt-assets-tile';

/** How long typing pauses before the search is sent. */
const SEARCH_DEBOUNCE_MS = 300;

type View = 'grid' | 'list';

const KIND_ICON: Readonly<Record<AssetKind, IconName>> = {
  image: 'image',
  video: 'video',
  audio: 'audio',
  font: 'folder',
};

function readStored(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

function store(key: string, value: string): void {
  try {
    localStorage.setItem(key, value);
  } catch {
    // Private mode: the choice lasts until the page closes.
  }
}

/** The kind, drawn: a tinted tile with the kind's icon, or `Aa` for a font. */
function KindArt({ kind, size = 20 }: { readonly kind: AssetKind; readonly size?: number }) {
  return (
    <span className="lt-assets-art" data-pastel={pastelOf(kind)} data-kind={kind} aria-hidden="true">
      {kind === 'font' ? <span className="lt-assets-art-font">Aa</span> : <Icon name={KIND_ICON[kind]} size={size} />}
    </span>
  );
}

/** True once the element has come near the viewport. Video tiles mount their video only then. */
function useNear<T extends Element>(): [RefObject<T | null>, boolean] {
  const ref = useRef<T>(null);
  const [near, setNear] = useState(false);
  useEffect(() => {
    const element = ref.current;
    if (!element || near) return;
    if (typeof IntersectionObserver === 'undefined') {
      setNear(true);
      return;
    }
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) {
          setNear(true);
          observer.disconnect();
        }
      },
      { rootMargin: '200px' },
    );
    observer.observe(element);
    return () => observer.disconnect();
  }, [near]);
  return [ref, near];
}

/**
 * The picture on a card: the image, a still of the video (playing while hovered), or the kind.
 * `#t=0.1` asks for a frame past the first, which browsers otherwise leave blank until play.
 */
function Thumb({ asset, playing }: { readonly asset: LibraryAsset; readonly playing: boolean }) {
  const [ref, near] = useNear<HTMLSpanElement>();
  const videoRef = useRef<HTMLVideoElement>(null);
  const [failed, setFailed] = useState(false);
  const shown = asset.url !== null && displayable(asset.url) && !failed;

  useEffect(() => {
    const video = videoRef.current;
    if (!video) return;
    if (playing && !reducedMotion()) {
      void video.play().catch(() => {});
    } else {
      video.pause();
    }
  }, [playing]);

  return (
    <span className="lt-assets-thumb" ref={ref} data-pastel={pastelOf(asset.kind)}>
      {shown && asset.kind === 'image' ? (
        <img src={asset.url ?? ''} alt="" loading="lazy" decoding="async" onError={() => setFailed(true)} />
      ) : shown && asset.kind === 'video' && near ? (
        <video
          ref={videoRef}
          src={`${asset.url}#t=0.1`}
          muted
          loop
          playsInline
          preload="metadata"
          onError={() => setFailed(true)}
        />
      ) : (
        <KindArt kind={asset.kind} size={22} />
      )}
      {asset.kind === 'audio' && <span className="lt-assets-bars" aria-hidden="true" />}
    </span>
  );
}

/** The heart. `labelled` adds the word, for the drawer; a card or a row has only the icon. */
function LikeButton({
  asset,
  onToggle,
  className,
  labelled = false,
}: {
  readonly asset: LibraryAsset;
  readonly onToggle: (asset: LibraryAsset) => void;
  readonly className: string;
  readonly labelled?: boolean;
}) {
  return (
    <button
      type="button"
      className={className}
      aria-pressed={asset.liked}
      aria-label={labelled ? undefined : asset.liked ? `Unlike ${asset.name}` : `Like ${asset.name}`}
      onClick={() => onToggle(asset)}
    >
      <Icon name="heart" size={16} />
      {labelled && (asset.liked ? 'Liked' : 'Like')}
    </button>
  );
}

/** "0:09 · 1,080×1,920 · 4.6 MB": what is known about the file, in one short line. */
function factsLine(asset: LibraryAsset): string {
  const parts: string[] = [];
  if (asset.durationMs !== null) parts.push(durationLabel(asset.durationMs));
  if (asset.width !== null && asset.height !== null) parts.push(dimensionsLabel(asset.width, asset.height));
  if (asset.bytes !== null) parts.push(bytesLabel(asset.bytes));
  return parts.length > 0 ? parts.join(' · ') : sourceLabel(asset.source);
}

function Card({
  asset,
  index,
  onOpen,
  onLike,
}: {
  readonly asset: LibraryAsset;
  readonly index: number;
  readonly onOpen: (asset: LibraryAsset) => void;
  readonly onLike: (asset: LibraryAsset) => void;
}) {
  const [hover, setHover] = useState(false);
  return (
    <li
      className="lt-assets-card"
      style={{ '--i': Math.min(index, 12) } as CSSProperties}
      onPointerEnter={() => setHover(true)}
      onPointerLeave={() => setHover(false)}
    >
      <Thumb asset={asset} playing={hover} />
      <LikeButton asset={asset} onToggle={onLike} className="lt-assets-like" />
      <UseIn links={labTargetsFor(asset)} className="lt-assets-use" label={`Use ${asset.name} in`} iconOnly />
      <button type="button" className="lt-assets-open" onClick={() => onOpen(asset)}>
        <span className="lt-assets-name">{asset.name}</span>
        <span className="lt-assets-facts">{factsLine(asset)}</span>
      </button>
    </li>
  );
}

function Row({
  asset,
  onOpen,
  onLike,
}: {
  readonly asset: LibraryAsset;
  readonly onOpen: (asset: LibraryAsset) => void;
  readonly onLike: (asset: LibraryAsset) => void;
}) {
  return (
    <tr>
      <th scope="row" className="lt-assets-row-name">
        <button type="button" className="lt-assets-row-open" onClick={() => onOpen(asset)}>
          <Thumb asset={asset} playing={false} />
          <span className="lt-assets-row-text">
            <span className="lt-cell-strong">{asset.name}</span>
            {asset.category && <span className="lt-cell-sub">{asset.category}</span>}
          </span>
        </button>
      </th>
      <td className="lt-assets-dim lt-assets-cap">{asset.kind}</td>
      <td className="lt-assets-dim">{sourceLabel(asset.source)}</td>
      <td className="lt-num">{dimensionsLabel(asset.width, asset.height)}</td>
      <td className="lt-num">{durationLabel(asset.durationMs)}</td>
      <td className="lt-num">{bytesLabel(asset.bytes)}</td>
      <td className="lt-num">{dateLabel(asset.createdAt)}</td>
      <td className="lt-assets-row-like">
        <UseIn links={labTargetsFor(asset)} className="lt-icon-btn" label={`Use ${asset.name} in`} iconOnly />
        <LikeButton asset={asset} onToggle={onLike} className="lt-icon-btn lt-assets-like-inline" />
      </td>
    </tr>
  );
}

/** The large preview in the drawer: the file itself, with controls, or the kind. */
function Preview({ asset }: { readonly asset: LibraryAsset }) {
  const shown = asset.url !== null && displayable(asset.url);
  return (
    <div className="lt-assets-preview" data-pastel={pastelOf(asset.kind)} data-kind={asset.kind}>
      {shown && asset.kind === 'image' ? (
        <img src={asset.url ?? ''} alt={asset.name} decoding="async" />
      ) : shown && asset.kind === 'video' ? (
        <video src={asset.url ?? ''} controls playsInline preload="metadata" aria-label={asset.name} />
      ) : shown && asset.kind === 'audio' ? (
        <div className="lt-assets-preview-audio">
          <KindArt kind="audio" size={28} />
          <audio src={asset.url ?? ''} controls preload="metadata" aria-label={asset.name} />
        </div>
      ) : (
        <KindArt kind={asset.kind} size={32} />
      )}
    </div>
  );
}

function Drawer({
  asset,
  onClose,
  onLike,
  onChanged,
  onDeleted,
}: {
  readonly asset: LibraryAsset;
  readonly onClose: () => void;
  readonly onLike: (asset: LibraryAsset) => void;
  readonly onChanged: (asset: LibraryAsset) => void;
  readonly onDeleted: (id: string) => void;
}) {
  const ids = useId();
  const ref = useRef<HTMLDialogElement>(null);
  const [name, setName] = useState(asset.name);
  const [category, setCategory] = useState(asset.category ?? '');
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<unknown>(null);
  const [confirming, setConfirming] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [deleteError, setDeleteError] = useState<unknown>(null);

  useEffect(() => {
    const dialog = ref.current;
    if (dialog && !dialog.open) dialog.showModal();
  }, []);

  // A different asset in the same drawer starts from its own label.
  useEffect(() => {
    setName(asset.name);
    setCategory(asset.category ?? '');
    setSaveError(null);
  }, [asset.id, asset.name, asset.category]);

  const close = useCallback(() => {
    const dialog = ref.current;
    if (!dialog || reducedMotion()) {
      onClose();
      return;
    }
    dialog.dataset.closing = 'true';
    window.setTimeout(onClose, 160);
  }, [onClose]);

  const copy = useCallback(async () => {
    if (asset.url === null) return;
    try {
      await navigator.clipboard.writeText(asset.url);
      toast('URL copied.', 'good');
    } catch {
      toast('The browser did not allow copying. Select the URL and copy it.', 'bad');
    }
  }, [asset.url]);

  const save = useCallback(
    async (event: FormEvent<HTMLFormElement>) => {
      event.preventDefault();
      const nextName = name.trim();
      const nextCategory = category.trim();
      if (nextName === '' || saving) return;
      const body: Record<string, unknown> = {};
      if (nextName !== asset.name) body.name = nextName;
      if (nextCategory !== (asset.category ?? '')) body.category = nextCategory === '' ? null : nextCategory;
      if (Object.keys(body).length === 0) return;
      setSaving(true);
      setSaveError(null);
      try {
        const updated = await patchAsset(asset.id, body);
        onChanged(updated ?? { ...asset, name: nextName, category: nextCategory || null });
        toast('Saved.', 'good');
      } catch (cause) {
        setSaveError(cause);
      } finally {
        setSaving(false);
      }
    },
    [asset, category, name, onChanged, saving],
  );

  const setTurbo = useCallback(
    async (enabled: boolean) => {
      onChanged({ ...asset, turboEnabled: enabled });
      try {
        await patchAsset(asset.id, { turboEnabled: enabled });
      } catch (cause) {
        onChanged({ ...asset, turboEnabled: !enabled });
        toast(apiErrorMessage(cause), 'bad');
      }
    },
    [asset, onChanged],
  );

  const remove = useCallback(async () => {
    setDeleting(true);
    setDeleteError(null);
    try {
      await deleteAsset(asset.id);
      setConfirming(false);
      onDeleted(asset.id);
      toast(`${asset.name} was deleted.`, 'good');
    } catch (cause) {
      setDeleteError(cause);
    } finally {
      setDeleting(false);
    }
  }, [asset.id, asset.name, onDeleted]);

  const changed = name.trim() !== asset.name || category.trim() !== (asset.category ?? '');

  return (
    <dialog
      ref={ref}
      className="lt-assets-drawer"
      aria-labelledby={`${ids}-title`}
      onCancel={(event) => {
        event.preventDefault();
        close();
      }}
      onClick={(event) => {
        // A press on the backdrop lands on the dialog itself.
        if (event.target === event.currentTarget) close();
      }}
    >
      <div className="lt-assets-drawer-inner">
        <header className="lt-assets-drawer-head">
          <h2 id={`${ids}-title`}>{asset.name}</h2>
          <button type="button" className="lt-icon-btn" aria-label="Close" onClick={close}>
            <Icon name="x" size={18} />
          </button>
        </header>

        <Preview asset={asset} />

        <div className="lt-assets-drawer-actions">
          <LikeButton asset={asset} onToggle={onLike} labelled className="lt-btn lt-btn-quiet lt-btn-sm lt-assets-like-btn" />
          <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" onClick={copy} disabled={asset.url === null}>
            Copy URL
          </button>
          {asset.url !== null && (
            <a
              className="lt-btn lt-btn-quiet lt-btn-sm"
              href={asset.url}
              download={downloadName(asset)}
              target="_blank"
              rel="noopener noreferrer"
            >
              <Icon name="download" size={14} />
              Download
            </a>
          )}
          <UseIn links={labTargetsFor(asset)} className="lt-btn lt-btn-primary lt-btn-sm" />
        </div>

        {asset.url !== null && asset.kind !== 'font' && (
          <section className="lt-share-section" aria-labelledby={`${ids}-share`}>
            <h3 id={`${ids}-share`}>Public link</h3>
            <SharePanel
              target={{ kind: 'asset', id: asset.id }}
              prompts={asset.source === 'lab'}
            />
          </section>
        )}

        <dl className="lt-assets-facts-list">
          <div>
            <dt>Kind</dt>
            <dd className="lt-assets-cap">{asset.kind}</dd>
          </div>
          <div>
            <dt>Source</dt>
            <dd>{sourceLabel(asset.source)}</dd>
          </div>
          <div>
            <dt>Size</dt>
            <dd className="lt-num">{bytesLabel(asset.bytes)}</dd>
          </div>
          <div>
            <dt>Dimensions</dt>
            <dd className="lt-num">{dimensionsLabel(asset.width, asset.height)}</dd>
          </div>
          <div>
            <dt>Length</dt>
            <dd className="lt-num">{durationLabel(asset.durationMs)}</dd>
          </div>
          <div>
            <dt>Added</dt>
            <dd>{dateTimeLabel(asset.createdAt)}</dd>
          </div>
          <div className="lt-assets-facts-wide">
            <dt>URL</dt>
            <dd>
              {asset.url === null ? '-' : <input className="lt-input lt-assets-url" readOnly value={asset.url} aria-label="Asset URL" onFocus={(event) => event.currentTarget.select()} />}
            </dd>
          </div>
          <div className="lt-assets-facts-wide">
            <dt>ID</dt>
            <dd className="lt-mono">{asset.id}</dd>
          </div>
        </dl>

        <form className="lt-assets-edit" onSubmit={save}>
          <div className="lt-field">
            <label htmlFor={`${ids}-name`}>Name</label>
            <input
              id={`${ids}-name`}
              className="lt-input"
              value={name}
              maxLength={120}
              onChange={(event) => setName(event.target.value)}
            />
          </div>
          <div className="lt-field">
            <label htmlFor={`${ids}-category`}>Category</label>
            <input
              id={`${ids}-category`}
              className="lt-input"
              value={category}
              maxLength={48}
              placeholder="b-roll"
              onChange={(event) => setCategory(event.target.value)}
            />
          </div>
          <button type="submit" className="lt-btn lt-btn-quiet lt-btn-sm" disabled={!changed || name.trim() === ''} aria-busy={saving}>
            {saving ? 'Saving' : 'Save'}
          </button>
          {saveError !== null && (
            <p className="lt-field-msg lt-assets-edit-msg" role="alert">
              {apiErrorMessage(saveError)}
            </p>
          )}
        </form>

        <label className="lt-switch lt-assets-turbo">
          <input type="checkbox" checked={asset.turboEnabled} onChange={(event) => void setTurbo(event.target.checked)} />
          <span className="lt-switch-track" aria-hidden="true" />
          Turbo formats may use this file
        </label>

        <footer className="lt-assets-drawer-foot">
          <button type="button" className="lt-btn lt-btn-ghost lt-btn-sm lt-assets-delete" onClick={() => setConfirming(true)}>
            Delete
          </button>
        </footer>
      </div>

      <Confirm
        open={confirming}
        title={`Delete ${asset.name}?`}
        confirmLabel="Delete"
        busyLabel="Deleting"
        tone="danger"
        busy={deleting}
        error={deleteError}
        onConfirm={() => void remove()}
        onCancel={() => {
          setConfirming(false);
          setDeleteError(null);
        }}
      >
        {asset.source === 'lab'
          ? 'It leaves the library. The Lab keeps its output.'
          : asset.source === 'upload'
            ? 'The file is deleted from storage. Decks that use it render without it.'
            : 'It leaves the library, with the copy Looptake stored. Decks that use it render without it.'}
      </Confirm>
    </dialog>
  );
}

/** Add a file by URL: a quiet form under the drop zone. */
function AddByUrl({ workspaceId, onAdded }: { readonly workspaceId: string | null; readonly onAdded: (asset: LibraryAsset | null) => void }) {
  const ids = useId();
  const [url, setUrl] = useState('');
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const submit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (saving) return;
    const value = url.trim();
    let parsed: URL | null = null;
    try {
      parsed = new URL(value);
    } catch {
      parsed = null;
    }
    if (parsed === null || (parsed.protocol !== 'https:' && parsed.protocol !== 'http:')) {
      setError('Paste a full URL that starts with https://.');
      return;
    }
    setSaving(true);
    setError(null);
    try {
      const created = await apiRequest<unknown>('POST', `${API_V1}/assets`, {
        body: { url: value, ...(workspaceId !== null ? { workspaceId } : {}) },
      });
      setUrl('');
      onAdded(toAsset(created));
      toast('Added. Looptake fetches and measures it now.', 'good');
    } catch (cause) {
      setError(apiErrorMessage(cause));
    } finally {
      setSaving(false);
    }
  };

  return (
    <form className="lt-assets-url-form" onSubmit={submit} noValidate>
      <label htmlFor={`${ids}-url`}>Or add by URL</label>
      <div className="lt-assets-url-row">
        <input
          id={`${ids}-url`}
          className="lt-input"
          type="url"
          inputMode="url"
          placeholder="https://"
          value={url}
          aria-invalid={error ? true : undefined}
          aria-describedby={error ? `${ids}-msg` : undefined}
          onChange={(event) => {
            setUrl(event.target.value);
            if (error) setError(null);
          }}
        />
        <button type="submit" className="lt-btn lt-btn-quiet lt-btn-sm" aria-busy={saving}>
          {saving ? 'Adding' : 'Add'}
        </button>
      </div>
      {error && (
        <p className="lt-field-msg" id={`${ids}-msg`} role="alert">
          {error}
        </p>
      )}
    </form>
  );
}

export default function Assets() {
  const ids = useId();
  const listHeadingId = `${ids}-list`;

  const [workspaceId, setWorkspaceId] = useState<string | null>(null);
  const [query, setQuery] = useState<LibraryQuery>(NO_QUERY);
  const [searchDraft, setSearchDraft] = useState('');
  const [view, setView] = useState<View>('grid');
  const [tile, setTile] = useState(TILE_DEFAULT);
  const [rows, setRows] = useState<readonly LibraryAsset[]>([]);
  const [openId, setOpenId] = useState<string | null>(null);

  // Read after mount: this island renders on the server first, without `window`.
  useEffect(() => {
    setWorkspaceId(currentWorkspaceId());
    if (readStored(VIEW_KEY) === 'list') setView('list');
    const stored = Number(readStored(TILE_KEY));
    if (Number.isFinite(stored) && stored >= TILE_MIN && stored <= TILE_MAX) setTile(stored);
  }, []);

  // The search is sent once typing pauses, and always from page one.
  useEffect(() => {
    const timer = window.setTimeout(() => {
      setQuery((previous) => (previous.search === searchDraft ? previous : { ...previous, search: searchDraft, page: 1 }));
    }, SEARCH_DEBOUNCE_MS);
    return () => window.clearTimeout(timer);
  }, [searchDraft]);

  const { data, pending, error, reload } = useLoad<readonly LibraryAsset[]>(
    (signal) => listAssets(query, PAGE_SIZE, workspaceId, signal),
    [query, workspaceId],
  );

  useEffect(() => {
    if (data !== null) setRows(data);
  }, [data]);

  const filter = useCallback((change: Partial<LibraryQuery>) => {
    setQuery((previous) => ({ ...previous, ...change, page: 1 }));
  }, []);

  const clear = useCallback(() => {
    setSearchDraft('');
    setQuery(NO_QUERY);
  }, []);

  const replace = useCallback((asset: LibraryAsset) => {
    setRows((previous) => previous.map((row) => (row.id === asset.id ? asset : row)));
  }, []);

  const like = useCallback(
    async (asset: LibraryAsset) => {
      const liked = !asset.liked;
      replace({ ...asset, liked });
      try {
        await patchAsset(asset.id, { liked });
      } catch (cause) {
        replace({ ...asset, liked: !liked });
        toast(apiErrorMessage(cause), 'bad');
      }
    },
    [replace],
  );

  const added = useCallback(
    (asset: LibraryAsset | null) => {
      if (asset !== null && query.page === 1 && !isFiltered(query)) {
        setRows((previous) => [asset, ...previous.filter((row) => row.id !== asset.id)]);
      }
      reload();
    },
    [query, reload],
  );

  const removed = useCallback((id: string) => {
    setOpenId(null);
    setRows((previous) => previous.filter((row) => row.id !== id));
  }, []);

  const pickView = (next: View) => {
    setView(next);
    store(VIEW_KEY, next);
  };

  const open = rows.find((row) => row.id === openId) ?? null;
  const filtered = isFiltered(query);
  const first = data === null && pending;
  const hasNext = rows.length === PAGE_SIZE;
  // Nothing to search or sort in a library that has never held a file.
  const bare = !first && !error && rows.length === 0 && !filtered && query.page === 1;

  return (
    <div className="lt-screen lt-assets" style={{ '--tile': `${tile}px` } as CSSProperties}>
      <header className="lt-screen-head">
        <div>
          <h1>Assets</h1>
          <p>Uploads, Lab outputs and imported files for this workspace.</p>
        </div>
      </header>

      <section className="lt-assets-add" aria-label="Add files">
        <Dropzone multiple workspaceId={workspaceId} onUploaded={(asset) => added(asset)} />
        <AddByUrl workspaceId={workspaceId} onAdded={added} />
      </section>

      <section className="lt-assets-library" aria-labelledby={listHeadingId}>
        <h2 id={listHeadingId} className="lt-sr-only">
          Library
        </h2>

        <div className="lt-assets-bar" hidden={bare}>
          <label className="lt-assets-search">
            <Icon name="search" size={16} />
            <span className="lt-sr-only">Search names and categories</span>
            <input
              className="lt-input"
              type="search"
              placeholder="Search"
              maxLength={100}
              value={searchDraft}
              onChange={(event) => setSearchDraft(event.target.value)}
            />
          </label>

          <div className="lt-assets-chips" role="group" aria-label="Kind">
            <button type="button" className="lt-filter-chip" aria-pressed={query.kind === ''} onClick={() => filter({ kind: '' })}>
              All
            </button>
            {ASSET_KINDS.map((kind) => (
              <button
                key={kind.id}
                type="button"
                className="lt-filter-chip"
                data-pastel={pastelOf(kind.id)}
                aria-pressed={query.kind === kind.id}
                onClick={() => filter({ kind: query.kind === kind.id ? '' : kind.id })}
              >
                {kind.label}
              </button>
            ))}
          </div>

          <label className="lt-assets-select">
            <span className="lt-sr-only">Source</span>
            <select
              className="lt-select"
              value={query.source}
              onChange={(event) => filter({ source: event.target.value as AssetSource | '' })}
            >
              <option value="">Any source</option>
              {ASSET_SOURCES.map((source) => (
                <option key={source.id} value={source.id}>
                  {source.label}
                </option>
              ))}
            </select>
          </label>

          <label className="lt-assets-select">
            <span className="lt-sr-only">Added</span>
            <select
              className="lt-select"
              value={query.date}
              onChange={(event) => filter({ date: event.target.value as DatePreset })}
            >
              {DATE_PRESETS.map((preset) => (
                <option key={preset.id} value={preset.id}>
                  {preset.label}
                </option>
              ))}
            </select>
          </label>

          <button
            type="button"
            className="lt-filter-chip lt-assets-liked-chip"
            aria-pressed={query.liked}
            onClick={() => filter({ liked: !query.liked })}
          >
            <Icon name="heart" size={14} />
            Liked
          </button>

          {filtered && (
            <button type="button" className="lt-btn lt-btn-ghost lt-btn-sm" onClick={clear}>
              Clear
            </button>
          )}

          <div className="lt-assets-view">
            {view === 'grid' && (
              <label className="lt-assets-size">
                <span className="lt-sr-only">Tile size</span>
                <Icon name="image" size={12} />
                <input
                  type="range"
                  min={TILE_MIN}
                  max={TILE_MAX}
                  step={16}
                  value={tile}
                  onChange={(event) => {
                    const next = Number(event.target.value);
                    setTile(next);
                    store(TILE_KEY, String(next));
                  }}
                />
                <Icon name="image" size={18} />
              </label>
            )}
            <div className="lt-seg lt-assets-seg" role="radiogroup" aria-label="View">
              <span className="lt-seg-pill" data-at={view === 'grid' ? 0 : 1} aria-hidden="true" />
              <button type="button" role="radio" aria-checked={view === 'grid'} aria-label="Grid" onClick={() => pickView('grid')}>
                <Icon name="dashboard" size={14} />
              </button>
              <button type="button" role="radio" aria-checked={view === 'list'} aria-label="List" onClick={() => pickView('list')}>
                <Icon name="menu" size={14} />
              </button>
            </div>
          </div>
        </div>

        <p className="lt-assets-status" role="status" hidden={bare}>
          {pending && data !== null
            ? 'Updating.'
            : error
              ? ''
              : `${rows.length === 0 ? 'Nothing' : `${rows.length} ${rows.length === 1 ? 'file' : 'files'}`} on page ${query.page}, ${describeQuery(query)}.`}
        </p>

        {first ? (
          <Loading label="Reading the library." rows={4} height="9rem" />
        ) : error ? (
          <>
            <Failed error={error} onRetry={reload} title="The library did not load." />
            {needsAccount(error) && (
              <p>
                <a className="lt-btn lt-btn-quiet lt-btn-sm" href="/app/sign-in">
                  Sign in
                </a>
              </p>
            )}
          </>
        ) : rows.length === 0 ? (
          filtered || query.page > 1 ? (
            <Empty
              title="Nothing matches"
              media={EMPTY_MEDIA.assets}
              action={
                <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" onClick={clear}>
                  Clear the filters
                </button>
              }
            >
              No file in this workspace is {describeQuery(query)}.
            </Empty>
          ) : (
            <Empty
              title="Your library is empty"
              media={EMPTY_MEDIA.assets}
              action={
                <a className="lt-btn lt-btn-primary" href={withCurrentWorkspace('/app/lab')}>
                  <Icon name="lab" size={16} />
                  Open the Lab
                </a>
              }
            >
              Drop files above, or make something in the Lab. Lab outputs show up here.
            </Empty>
          )
        ) : view === 'grid' ? (
          <ul className={pending ? 'lt-assets-grid lt-refreshing' : 'lt-assets-grid'} aria-busy={pending || undefined}>
            {rows.map((asset, index) => (
              <Card key={asset.id} asset={asset} index={index} onOpen={(row) => setOpenId(row.id)} onLike={like} />
            ))}
          </ul>
        ) : (
          <div className={pending ? 'lt-table-wrap lt-refreshing' : 'lt-table-wrap'} tabIndex={0} role="region" aria-label={`Assets, page ${query.page}`}>
            <table className="lt-table lt-assets-table">
              <thead>
                <tr>
                  <th scope="col">Name</th>
                  <th scope="col">Kind</th>
                  <th scope="col">Source</th>
                  <th scope="col" className="lt-num">
                    Dimensions
                  </th>
                  <th scope="col" className="lt-num">
                    Length
                  </th>
                  <th scope="col" className="lt-num">
                    Size
                  </th>
                  <th scope="col" className="lt-num">
                    Added
                  </th>
                  <th scope="col">
                    <span className="lt-sr-only">Liked</span>
                  </th>
                </tr>
              </thead>
              <tbody>
                {rows.map((asset) => (
                  <Row key={asset.id} asset={asset} onOpen={(row) => setOpenId(row.id)} onLike={like} />
                ))}
              </tbody>
            </table>
          </div>
        )}

        {(query.page > 1 || hasNext) && (
          <nav className="lt-pager" aria-label="Library pages">
            <div className="lt-cluster">
              <button
                type="button"
                className="lt-btn lt-btn-quiet lt-btn-sm"
                aria-disabled={query.page === 1}
                onClick={() => {
                  if (query.page > 1) setQuery((previous) => ({ ...previous, page: previous.page - 1 }));
                }}
              >
                Previous
              </button>
              <button
                type="button"
                className="lt-btn lt-btn-quiet lt-btn-sm"
                aria-disabled={!hasNext}
                onClick={() => {
                  if (hasNext) setQuery((previous) => ({ ...previous, page: previous.page + 1 }));
                }}
              >
                Next
              </button>
            </div>
            <p className="lt-pager-count">
              Page <span className="lt-num">{query.page}</span>
            </p>
          </nav>
        )}
      </section>

      {open !== null && (
        <Drawer asset={open} onClose={() => setOpenId(null)} onLike={like} onChanged={replace} onDeleted={removed} />
      )}
    </div>
  );
}
