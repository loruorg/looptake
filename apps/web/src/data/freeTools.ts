/**
 * The free tools, in the order the site lists them. The tools page, the home page, the links from
 * one tool to the next and `llms.txt` all read this list.
 */

export interface FreeTool {
  readonly slug: string;
  readonly href: string;
  readonly name: string;
  readonly blurb: string;
  /** Runs in the browser with no account: nothing the visitor adds is uploaded. */
  readonly browser: boolean;
}

const tool = (slug: string, name: string, blurb: string, browser = true): FreeTool => ({ slug, href: `/${slug}`, name, blurb, browser });

export const FREE_TOOLS: readonly FreeTool[] = [
  tool('video-prompt-builder', 'Video prompt builder', 'Pick the camera move, lens and light. Copy a prompt for any video model.'),
  tool('last-frame-extractor', 'Last frame extractor', 'Save the last frame of a clip and start the next shot from it.'),
  tool('hook-analyzer', 'Hook analyzer', 'Score the first line of a video and see which words help or hurt.'),
  tool('safe-zone-checker', 'Safe zone checker', 'See what TikTok, Reels and Shorts cover on your frame.'),
  tool('ai-video-cost', 'AI video cost calculator', 'What your video costs, from the price per second of each video model.'),
  tool('script-timer', 'Script timer', 'Find out if a script fits 15, 30 or 60 seconds.'),
  tool('caption-length-checker', 'Caption length checker', 'Check a caption and its hashtags against every limit.'),
  tool('engagement-rate-calculator', 'Engagement rate calculator', 'Turn a post’s numbers into a rate by views and by followers.'),
  tool('ugc-rate-calculator', 'UGC rate calculator', 'Build a quote from your hours, usage rights and rush fee.'),
  tool('stat-video-maker', 'Stat video maker', 'One number, counted up, in a vertical video.', false),
  tool('free-ai-ugc-generator', 'Free AI UGC generator', 'Write a short script, pick a presenter, get a UGC-style video.', false),
  tool('tiktok-to-mp3', 'TikTok to MP3', 'Get the audio of a public TikTok as a file.', false),
  tool('reel-to-mp3', 'Reel to MP3', 'Get the audio of a public Instagram Reel.', false),
  tool('shorts-to-mp3', 'Shorts to MP3', 'Get the audio of a public YouTube Short.', false),
];

export const BROWSER_TOOLS: readonly FreeTool[] = FREE_TOOLS.filter((entry) => entry.browser);

export function freeTool(slug: string): FreeTool {
  const found = FREE_TOOLS.find((entry) => entry.slug === slug);
  if (!found) throw new Error(`freeTools: no tool "${slug}"`);
  return found;
}
