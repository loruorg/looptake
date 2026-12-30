/**
 * The stars of the repository, asked once for each build. The worker (`workers/web`) puts a newer
 * number in `[data-stars]`. Null when GitHub does not answer: the button then shows no number.
 */
import { GITHUB_URL } from '../data/nav';

async function ask(): Promise<number | null> {
  const repo = new URL(GITHUB_URL).pathname;
  try {
    const answer = await fetch(`https://api.github.com/repos${repo}`, { headers: { 'user-agent': 'site-build' }, signal: AbortSignal.timeout(5000) });
    if (!answer.ok) throw new Error(`GitHub answered ${answer.status}`);
    const { stargazers_count: count } = (await answer.json()) as { stargazers_count?: unknown };
    return typeof count === 'number' ? count : null;
  } catch (error) {
    console.info(`stars: no number in this build (${error instanceof Error ? error.message : 'unknown error'})`);
    return null;
  }
}

export const STARS = await ask();
