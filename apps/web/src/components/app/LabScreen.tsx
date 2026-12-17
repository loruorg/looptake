/**
 * The Lab, or a note for a tool it cannot run yet. A tool card links `?mode=<tool>`; when the Lab
 * has no such mode, the screen shows the tool's guide (above, from `ToolGuide`), this note with the
 * tool's loop, and the tools that work today. Never the Lab's form under another tool's name.
 */
import { useEffect, useRef, useState } from 'react';
import Lab from './Lab';
import Icon from './Icon';
import { TOOLS_BY_ID, type Tool } from '../../data/appTools';
import { TOOL_MEDIA } from '../../data/toolMedia';
import { SOON_PATHS, comingSoon } from './soon';
import { reducedMotion, withCurrentWorkspace } from './media';
import { useCostUnit } from '../../lib/cost';

function ComingSoon({ tool }: { readonly tool: Tool }) {
  const media = TOOL_MEDIA[tool.id];
  const path = SOON_PATHS[tool.id];
  const instead = (path?.instead ?? ['video', 'image', 'lipsync']).map((id) => TOOLS_BY_ID.get(id)).filter((entry) => entry !== undefined);
  const video = useRef<HTMLVideoElement>(null);
  useEffect(() => {
    if (!reducedMotion()) void video.current?.play().catch(() => {});
  }, []);

  return (
    <section className="lt-soon lt-mesh" data-pastel={tool.pastel} aria-labelledby="lt-soon-title">
      <figure className="lt-soon-media">
        {media.preview ? (
          <video ref={video} src={media.preview} poster={media.poster} muted loop playsInline aria-hidden="true" />
        ) : (
          <img src={media.poster} alt="" />
        )}
      </figure>
      <div className="lt-soon-body">
        <span className="lt-pill" data-tone={tool.pastel}>
          <span className="lt-tone-dot" aria-hidden="true" />
          Coming soon
        </span>
        <h1 id="lt-soon-title">{tool.label}</h1>
        <p>
          {tool.line}. It is not in the Lab yet. The steps above show how it works. Until it lands, this
          does the job:
        </p>
        <div className="lt-cluster">
          {path && (
            <a className="lt-btn lt-btn-primary" href={withCurrentWorkspace(path.href)}>
              {path.label}
              <Icon name="arrow" size={15} />
            </a>
          )}
          <a className="lt-btn lt-btn-quiet" href={withCurrentWorkspace('/app/lab')}>
            Open the Lab
          </a>
        </div>
        <p className="lt-soon-head">Ready now</p>
        <ul className="lt-soon-tools" role="list">
          {instead.map((entry) => (
            <li key={entry.id}>
              <a href={withCurrentWorkspace(entry.href)} data-pastel={entry.pastel}>
                <img src={TOOL_MEDIA[entry.id].poster} alt="" loading="lazy" decoding="async" />
                <span>
                  <strong>{entry.label}</strong>
                  <span>{entry.line}</span>
                </span>
              </a>
            </li>
          ))}
        </ul>
      </div>
    </section>
  );
}

export default function LabScreen() {
  useCostUnit();
  // The page is prerendered without a query string, so the mode is read after hydration.
  const [soon, setSoon] = useState<Tool | null>(null);
  useEffect(() => {
    setSoon(comingSoon(new URLSearchParams(window.location.search).get('mode')));
  }, []);
  return soon ? <ComingSoon tool={soon} /> : <Lab />;
}
