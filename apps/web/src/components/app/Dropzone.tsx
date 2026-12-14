/**
 * Drop or choose files, check them, upload them straight to storage, and hand back the asset.
 *
 * Each file is checked before any request (type, and size against its kind's limit), then sent
 * through `uploadFile` in `lib/uploads.ts`: `POST /uploads`, a `PUT` to the bucket with progress,
 * `POST /uploads/{id}/complete`. Every file gets a row with a preview (the image itself, a frame of
 * the video, or the waveform of the audio), a progress bar, and Cancel or Retry. Finished rows fade
 * out after a few seconds; refused and failed rows stay until removed.
 *
 * Props:
 * - `onUploaded(asset, file)`: required. Called once per file, after the asset is in the library.
 *   `asset` is a `LibraryAsset` (`lib/assets.ts`): `id`, `url`, `kind`, `name`, `bytes`, `width`,
 *   `height`, `durationMs`, `source: 'upload'` and the rest of the `GET /assets` row. Dimensions
 *   and duration are null until the worker has measured the file.
 * - `accept`: the kinds this drop takes, from `'image' | 'video' | 'audio'`. Default: all three.
 *   A file of another kind is refused with a sentence that names the kinds.
 * - `multiple`: take several files at once. Default `false`: the first file of a drop is used.
 * - `workspaceId`: the library the files go to. Default: the `?workspace=` of the page, else the
 *   team's default workspace.
 * - `category`: a library grouping given to every file. Default: none.
 * - `label`: the prompt inside the target. Default: "Drop a file or choose one" (plural with
 *   `multiple`).
 * - `hint`: the line under it. Default: the formats and limits of `accept`.
 * - `compact`: a one-line target for a tight panel. Default `false`.
 * - `disabled`: refuses drops and clicks. Uploads already running continue.
 *
 * Styles are in `Dropzone.css`, imported here, so the component works on any page.
 */
import { useCallback, useEffect, useId, useRef, useState } from 'react';
import type { DragEvent } from 'react';
import { apiErrorMessage } from '../../lib/api';
import type { LibraryAsset } from '../../lib/assets';
import { bytesLabel } from '../../lib/assets';
import {
  ALL_UPLOAD_KINDS,
  acceptAttribute,
  acceptHint,
  checkFile,
  percentOf,
  uploadFile,
  waveformPeaks,
} from '../../lib/uploads';
import type { UploadKind } from '../../lib/uploads';
import { currentWorkspaceId } from '../../lib/workspace';
import Icon from './Icon';
import type { IconName } from './icons';
import './Dropzone.css';

export interface DropzoneProps {
  readonly onUploaded: (asset: LibraryAsset, file: File) => void;
  readonly accept?: readonly UploadKind[];
  readonly multiple?: boolean;
  readonly workspaceId?: string | null;
  readonly category?: string;
  readonly label?: string;
  readonly hint?: string;
  readonly compact?: boolean;
  readonly disabled?: boolean;
}

type Status = 'refused' | 'uploading' | 'done' | 'failed' | 'cancelled';

type Preview =
  | { readonly type: 'none' }
  | { readonly type: 'image'; readonly src: string }
  | { readonly type: 'wave'; readonly peaks: readonly number[] };

interface Item {
  readonly id: string;
  readonly file: File;
  readonly kind: UploadKind | null;
  readonly contentType: string | null;
  readonly status: Status;
  readonly percent: number;
  /** The refusal or failure, as a sentence. */
  readonly message: string | null;
  readonly preview: Preview;
}

const ICON_OF: Readonly<Record<UploadKind, IconName>> = { image: 'image', video: 'video', audio: 'audio' };
const PASTEL_OF: Readonly<Record<UploadKind, string>> = { image: 'rose', video: 'sky', audio: 'mint' };

/** How long a finished row stays before it fades. */
const DONE_MS = 4_000;
/** Bars in an audio preview. */
const WAVE_BARS = 28;
/** Audio over this size is not decoded for a preview: decoding holds the whole signal in memory. */
const WAVE_MAX_BYTES = 12 * 1024 * 1024;
/** The longest a video frame may take before the preview gives up and shows the kind. */
const FRAME_TIMEOUT_MS = 5_000;

let counter = 0;
function nextId(): string {
  counter += 1;
  return `drop-${counter}`;
}

/** A frame a short way into the video, as a JPEG data URL, from a video element never attached. */
function videoFrame(file: File): Promise<string | null> {
  return new Promise((resolve) => {
    const src = URL.createObjectURL(file);
    const video = document.createElement('video');
    let settled = false;
    const finish = (value: string | null) => {
      if (settled) return;
      settled = true;
      window.clearTimeout(timer);
      video.removeAttribute('src');
      video.load();
      URL.revokeObjectURL(src);
      resolve(value);
    };
    const timer = window.setTimeout(() => finish(null), FRAME_TIMEOUT_MS);
    video.muted = true;
    video.playsInline = true;
    video.preload = 'auto';
    video.addEventListener('error', () => finish(null), { once: true });
    video.addEventListener(
      'loadedmetadata',
      () => {
        // Past the first frame, which is often black, and never past the end.
        video.currentTime = Number.isFinite(video.duration) ? Math.min(1, video.duration / 4) : 0;
      },
      { once: true },
    );
    video.addEventListener(
      'seeked',
      () => {
        const width = 160;
        const height = video.videoWidth > 0 ? Math.round((width * video.videoHeight) / video.videoWidth) : 90;
        const canvas = document.createElement('canvas');
        canvas.width = width;
        canvas.height = Math.max(1, Math.min(height, 320));
        const context = canvas.getContext('2d');
        if (!context || video.videoWidth === 0) {
          finish(null);
          return;
        }
        context.drawImage(video, 0, 0, canvas.width, canvas.height);
        try {
          finish(canvas.toDataURL('image/jpeg', 0.72));
        } catch {
          finish(null);
        }
      },
      { once: true },
    );
    video.src = src;
  });
}

/** Waveform peaks for an audio file, decoded at a low rate, or null when it cannot be decoded. */
async function audioPeaks(file: File): Promise<readonly number[] | null> {
  if (file.size > WAVE_MAX_BYTES || typeof OfflineAudioContext === 'undefined') return null;
  try {
    // A low sample rate: the preview needs the envelope, not the signal.
    const context = new OfflineAudioContext(1, 1, 8_000);
    const buffer = await context.decodeAudioData(await file.arrayBuffer());
    return waveformPeaks(buffer.getChannelData(0), WAVE_BARS);
  } catch {
    return null;
  }
}

function Thumb({ item }: { readonly item: Item }) {
  const pastel = item.kind ? PASTEL_OF[item.kind] : undefined;
  return (
    <span className="lt-drop-thumb" data-pastel={pastel} aria-hidden="true">
      {item.preview.type === 'image' ? (
        <img src={item.preview.src} alt="" decoding="async" />
      ) : item.preview.type === 'wave' ? (
        <svg className="lt-drop-wave" viewBox={`0 0 ${WAVE_BARS * 3} 24`} preserveAspectRatio="none">
          {item.preview.peaks.map((peak, index) => {
            const height = Math.max(2, peak * 22);
            return <rect key={index} x={index * 3} y={(24 - height) / 2} width={2} height={height} rx={1} />;
          })}
        </svg>
      ) : (
        <Icon name={item.kind ? ICON_OF[item.kind] : 'folder'} size={18} />
      )}
    </span>
  );
}

function statusLine(item: Item): string {
  const size = bytesLabel(item.file.size);
  switch (item.status) {
    case 'uploading':
      return `${size} · ${item.percent}%`;
    case 'done':
      return `${size} · Added to the library`;
    case 'cancelled':
      return `${size} · Cancelled`;
    default:
      return item.message ?? size;
  }
}

export default function Dropzone({
  onUploaded,
  accept = ALL_UPLOAD_KINDS,
  multiple = false,
  workspaceId,
  category,
  label,
  hint,
  compact = false,
  disabled = false,
}: DropzoneProps) {
  const ids = useId();
  const inputRef = useRef<HTMLInputElement>(null);
  const [items, setItems] = useState<readonly Item[]>([]);
  const [over, setOver] = useState(false);
  const depth = useRef(0);
  const controllers = useRef(new Map<string, AbortController>());
  const blobs = useRef(new Map<string, string>());
  const timers = useRef(new Map<string, number>());
  const onUploadedRef = useRef(onUploaded);
  onUploadedRef.current = onUploaded;

  // The page's workspace is read after mount: this island renders on the server first.
  const [pageWorkspace, setPageWorkspace] = useState<string | null>(null);
  useEffect(() => setPageWorkspace(currentWorkspaceId()), []);
  const target = workspaceId === undefined ? pageWorkspace : workspaceId;

  useEffect(() => {
    const live = { controllers: controllers.current, blobs: blobs.current, timers: timers.current };
    return () => {
      for (const controller of live.controllers.values()) controller.abort();
      for (const src of live.blobs.values()) URL.revokeObjectURL(src);
      for (const timer of live.timers.values()) window.clearTimeout(timer);
    };
  }, []);

  const patch = useCallback((id: string, change: Partial<Item>) => {
    setItems((previous) => previous.map((item) => (item.id === id ? { ...item, ...change } : item)));
  }, []);

  const remove = useCallback((id: string) => {
    controllers.current.get(id)?.abort();
    controllers.current.delete(id);
    const src = blobs.current.get(id);
    if (src) URL.revokeObjectURL(src);
    blobs.current.delete(id);
    window.clearTimeout(timers.current.get(id));
    timers.current.delete(id);
    setItems((previous) => previous.filter((item) => item.id !== id));
  }, []);

  const preview = useCallback(
    (id: string, file: File, kind: UploadKind | null) => {
      if (kind === 'image') {
        const src = URL.createObjectURL(file);
        blobs.current.set(id, src);
        patch(id, { preview: { type: 'image', src } });
      } else if (kind === 'video') {
        void videoFrame(file).then((src) => {
          if (src) patch(id, { preview: { type: 'image', src } });
        });
      } else if (kind === 'audio') {
        void audioPeaks(file).then((peaks) => {
          if (peaks) patch(id, { preview: { type: 'wave', peaks } });
        });
      }
    },
    [patch],
  );

  const start = useCallback(
    (item: Item) => {
      if (item.contentType === null) return;
      const controller = new AbortController();
      controllers.current.set(item.id, controller);
      patch(item.id, { status: 'uploading', percent: 0, message: null });
      uploadFile(item.file, {
        contentType: item.contentType,
        workspaceId: target,
        category,
        signal: controller.signal,
        onProgress: (loaded, total) => patch(item.id, { percent: percentOf(loaded, total) }),
      }).then(
        (asset) => {
          controllers.current.delete(item.id);
          patch(item.id, { status: 'done', percent: 100 });
          onUploadedRef.current(asset, item.file);
          timers.current.set(
            item.id,
            window.setTimeout(() => remove(item.id), DONE_MS),
          );
        },
        (cause: unknown) => {
          controllers.current.delete(item.id);
          if (cause instanceof DOMException && cause.name === 'AbortError') {
            patch(item.id, { status: 'cancelled' });
            return;
          }
          patch(item.id, { status: 'failed', message: apiErrorMessage(cause) });
        },
      );
    },
    [category, patch, remove, target],
  );

  const take = useCallback(
    (files: readonly File[]) => {
      if (disabled || files.length === 0) return;
      const chosen = multiple ? files : files.slice(0, 1);
      const added: Item[] = chosen.map((file) => {
        const check = checkFile(file, accept);
        return {
          id: nextId(),
          file,
          kind: check.ok ? check.kind : null,
          contentType: check.ok ? check.contentType : null,
          status: check.ok ? 'uploading' : 'refused',
          percent: 0,
          message: check.ok ? null : check.reason,
          preview: { type: 'none' },
        };
      });
      setItems((previous) => [...previous, ...added]);
      for (const item of added) {
        preview(item.id, item.file, item.kind);
        if (item.status === 'uploading') start(item);
      }
    },
    [accept, disabled, multiple, preview, start],
  );

  const onDrag = (event: DragEvent<HTMLDivElement>) => {
    if (!event.dataTransfer.types.includes('Files')) return;
    event.preventDefault();
    if (disabled) {
      event.dataTransfer.dropEffect = 'none';
      return;
    }
    event.dataTransfer.dropEffect = 'copy';
    if (event.type === 'dragenter') {
      depth.current += 1;
      setOver(true);
    } else if (event.type === 'dragleave') {
      depth.current = Math.max(0, depth.current - 1);
      if (depth.current === 0) setOver(false);
    }
  };

  const onDrop = (event: DragEvent<HTMLDivElement>) => {
    if (!event.dataTransfer.types.includes('Files')) return;
    event.preventDefault();
    depth.current = 0;
    setOver(false);
    take([...event.dataTransfer.files]);
  };

  const prompt = label ?? (multiple ? 'Drop files or choose them' : 'Drop a file or choose one');
  const hintId = `${ids}-hint`;

  return (
    <div
      className="lt-drop"
      data-over={over || undefined}
      data-compact={compact || undefined}
      data-disabled={disabled || undefined}
      onDragEnter={onDrag}
      onDragOver={onDrag}
      onDragLeave={onDrag}
      onDrop={onDrop}
    >
      <input
        ref={inputRef}
        className="lt-drop-input"
        type="file"
        tabIndex={-1}
        aria-hidden="true"
        accept={acceptAttribute(accept)}
        multiple={multiple}
        onChange={(event) => {
          take([...(event.target.files ?? [])]);
          // The same file can be chosen again after a refusal.
          event.target.value = '';
        }}
      />
      <button
        type="button"
        className="lt-drop-target"
        aria-describedby={hintId}
        aria-disabled={disabled || undefined}
        onClick={() => {
          if (!disabled) inputRef.current?.click();
        }}
      >
        <span className="lt-drop-badge" aria-hidden="true">
          <Icon name="upload" size={compact ? 16 : 20} />
        </span>
        <span className="lt-drop-copy">
          <span className="lt-drop-prompt">{prompt}</span>
          <span className="lt-drop-hint" id={hintId}>
            {hint ?? acceptHint(accept)}
          </span>
        </span>
      </button>

      {items.length > 0 && (
        <ul className="lt-drop-list" aria-label="Uploads">
          {items.map((item) => (
            <li key={item.id} className="lt-drop-item" data-status={item.status}>
              <Thumb item={item} />
              <div className="lt-drop-body">
                <p className="lt-drop-name" title={item.file.name}>
                  {item.file.name}
                </p>
                <p className="lt-drop-line" role={item.status === 'refused' || item.status === 'failed' ? 'alert' : undefined}>
                  {item.status === 'done' && <Icon name="check" size={12} />}
                  {statusLine(item)}
                </p>
                {(item.status === 'uploading' || item.status === 'done') && (
                  <div
                    className="lt-drop-bar"
                    role="progressbar"
                    aria-label={`Uploading ${item.file.name}`}
                    aria-valuemin={0}
                    aria-valuemax={100}
                    aria-valuenow={item.percent}
                  >
                    <span style={{ transform: `scaleX(${item.percent / 100})` }} />
                  </div>
                )}
              </div>
              <div className="lt-drop-actions">
                {item.status === 'uploading' && (
                  <button
                    type="button"
                    className="lt-btn lt-btn-ghost lt-btn-sm"
                    onClick={() => controllers.current.get(item.id)?.abort()}
                  >
                    Cancel
                  </button>
                )}
                {(item.status === 'failed' || item.status === 'cancelled') && (
                  <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" onClick={() => start(item)}>
                    <Icon name="repeat" size={14} />
                    Retry
                  </button>
                )}
                {item.status !== 'uploading' && (
                  <button
                    type="button"
                    className="lt-icon-btn lt-drop-remove"
                    aria-label={`Remove ${item.file.name} from this list`}
                    onClick={() => remove(item.id)}
                  >
                    <Icon name="x" size={14} />
                  </button>
                )}
              </div>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
