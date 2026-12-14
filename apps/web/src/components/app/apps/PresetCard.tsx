/**
 * One preset on the Apps screen: its preview loop, name and line. The loop plays while the card
 * is hovered or focused; on a touch screen, while most of it is in view. Before that only the
 * poster loads.
 */
import { useEffect, useRef } from 'react';

export interface CardMedia {
  readonly preview: string;
  readonly poster: string;
}

interface Props {
  readonly href: string;
  readonly name: string;
  readonly summary: string;
  readonly media: CardMedia | null;
  /** A short word over the media: "Effect", "Camera". */
  readonly label?: string;
}

export default function PresetCard({ href, name, summary, media, label }: Props) {
  const video = useRef<HTMLVideoElement>(null);

  useEffect(() => {
    const element = video.current;
    if (element === null || !window.matchMedia('(hover: none)').matches) return;
    const observer = new IntersectionObserver(
      ([entry]) => {
        if (entry?.isIntersecting) void element.play().catch(() => undefined);
        else element.pause();
      },
      { threshold: 0.6 },
    );
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  const play = () => void video.current?.play().catch(() => undefined);
  const stop = () => video.current?.pause();

  return (
    <a className="lt-preset" href={href} onPointerEnter={play} onPointerLeave={stop} onFocus={play} onBlur={stop}>
      <span className="lt-preset-media" aria-hidden="true">
        {media ? (
          <video ref={video} src={media.preview} poster={media.poster} muted loop playsInline preload="none" />
        ) : (
          <span className="lt-preset-blank">{name.charAt(0)}</span>
        )}
        {label && <span className="lt-preset-label">{label}</span>}
      </span>
      <span className="lt-preset-name">{name}</span>
      <span className="lt-preset-line">{summary}</span>
    </a>
  );
}
