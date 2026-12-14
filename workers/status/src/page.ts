/** The status page: one HTML document, no script, no external requests. */
import { HISTORY_DAYS, type ServiceSummary, type Summary } from './state.ts';

const escape = (text: string) =>
  text.replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]!);

/** Floored, so a day with one failed check never reads 100%. */
export const percent = (share: number) => `${(Math.floor(share * 10_000) / 100).toFixed(2)}%`;

const utc = (iso: string) => `${iso.slice(0, 10)} ${iso.slice(11, 16)} UTC`;

function headline(summary: Summary): string {
  const down = summary.services.filter((s) => s.status === 'down');
  if (down.length === 0) return summary.checkedAt ? 'All services are up.' : 'No checks yet.';
  const names = down.map((s) => s.name);
  return `${names.length === 1 ? names[0] : `${names.slice(0, -1).join(', ')} and ${names.at(-1)}`} ${names.length === 1 ? 'is' : 'are'} down.`;
}

function now(service: ServiceSummary): string {
  const latest = service.latest;
  if (!latest) return 'No checks yet';
  return latest.ok ? `Up, ${latest.ms} ms` : `Down: ${escape(latest.error ?? 'failed')}`;
}

function bars(service: ServiceSummary): string {
  return service.days
    .map((day) => {
      const state = day.uptime === null ? 'none' : day.uptime === 1 ? 'up' : 'down';
      const label = day.uptime === null ? `${day.date}: no data` : `${day.date}: ${percent(day.uptime)} of ${day.checks} checks`;
      return `<span class="bar ${state}" title="${label}"></span>`;
    })
    .join('');
}

function serviceBlock(service: ServiceSummary): string {
  const total = service.uptime === null ? 'No data' : `${percent(service.uptime)} uptime`;
  return `<li class="service">
  <div class="row">
    <h2>${escape(service.name)}</h2>
    <span class="now ${service.status}"><span class="dot"></span>${now(service)}</span>
  </div>
  <div class="bars" role="img" aria-label="${escape(service.name)}: ${total} over ${HISTORY_DAYS} days">${bars(service)}</div>
  <div class="scale"><span>${HISTORY_DAYS} days ago</span><span>${total}</span><span>Today</span></div>
</li>`;
}

const CSS = `
:root { --bg: #ffffff; --ink: #0d0d12; --dim: #4a4a58; --faint: #6b6b7b; --line: #e6e6ec; --up: #9fe3bd; --down: #f2a7ad; }
* { box-sizing: border-box; }
body { margin: 0; background: var(--bg); color: var(--ink); font: 16px/1.5 system-ui, -apple-system, 'Segoe UI', sans-serif; }
main { max-width: 760px; margin: 0 auto; padding: 48px 20px 64px; }
header { display: flex; justify-content: space-between; align-items: baseline; gap: 16px; }
.brand { font-weight: 700; font-size: 20px; letter-spacing: -0.01em; color: var(--ink); text-decoration: none; }
.brand span { color: var(--faint); font-weight: 500; }
.banner { margin: 32px 0 8px; padding: 20px 24px; border-radius: 16px; background: #f4f4f7; display: flex; align-items: center; gap: 12px; }
.banner.up { background: color-mix(in oklab, var(--up) 35%, white); }
.banner.down { background: color-mix(in oklab, var(--down) 35%, white); }
.banner h1 { margin: 0; font-size: 22px; line-height: 1.3; letter-spacing: -0.01em; }
.meta { margin: 0 0 32px; color: var(--faint); font-size: 14px; }
.dot { width: 10px; height: 10px; border-radius: 50%; background: var(--line); flex: none; display: inline-block; }
.up .dot { background: #2f9e66; }
.down .dot { background: #c62348; }
.banner .dot { width: 14px; height: 14px; }
ul { list-style: none; margin: 0; padding: 0; }
.service { padding: 20px 0; border-top: 1px solid var(--line); }
.row { display: flex; justify-content: space-between; align-items: center; gap: 12px; margin-bottom: 12px; }
h2 { margin: 0; font-size: 17px; font-weight: 600; }
.now { display: inline-flex; align-items: center; gap: 8px; color: var(--dim); font-size: 14px; text-align: right; }
.bars { display: grid; grid-template-columns: repeat(${HISTORY_DAYS}, 1fr); gap: 2px; height: 32px; }
.bar { border-radius: 2px; background: var(--line); }
.bar.up { background: var(--up); }
.bar.down { background: var(--down); }
.scale { display: flex; justify-content: space-between; margin-top: 6px; color: var(--faint); font-size: 13px; }
footer { margin-top: 32px; padding-top: 20px; border-top: 1px solid var(--line); color: var(--faint); font-size: 14px; display: flex; gap: 16px; flex-wrap: wrap; }
a { color: var(--ink); }
@media (max-width: 560px) { .bars { gap: 1px; height: 28px; } .scale span:nth-child(2) { display: none; } }
`;

export function renderPage(summary: Summary): string {
  const checked = summary.checkedAt
    ? `Last check ${utc(summary.checkedAt)}. Checks run every ${summary.intervalMinutes} minutes.`
    : `Checks run every ${summary.intervalMinutes} minutes.`;
  return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Looptake status</title>
<meta name="description" content="Live status and ${HISTORY_DAYS}-day uptime of the Looptake API, website, model catalog and media CDN.">
<link rel="canonical" href="https://status.looptake.com/">
<style>${CSS}</style>
</head>
<body>
<main>
<header><a class="brand" href="https://looptake.com/">Looptake <span>status</span></a></header>
<section class="banner ${summary.status}"><span class="dot"></span><h1>${headline(summary)}</h1></section>
<p class="meta">${checked}</p>
<ul>
${summary.services.map(serviceBlock).join('\n')}
</ul>
<footer><a href="https://looptake.com/">looptake.com</a><a href="/api/status">JSON</a><span>Times in UTC. Each bar is one day.</span></footer>
</main>
</body>
</html>
`;
}
