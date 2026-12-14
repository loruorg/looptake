/**
 * The app's tools and sections: one list for the sidebar, the command palette, the Explore grid
 * and the "How it works" guide, so a tool has one name, one line, one pastel and one address.
 *
 * Every tool opens the Lab on its own mode: `/app/lab?mode=<mode>`.
 */
import type { IconName } from '../components/app/icons';

/** The creative tools. Each has a card on Explore and media in `toolMedia.ts`. */
export type ToolId =
  | 'lab'
  | 'image'
  | 'video'
  | 'speech'
  | 'voice'
  | 'music'
  | 'lipsync'
  | 'dub'
  | 'caption'
  | 'remix'
  | 'faceswap'
  | 'influencer'
  | 'upscale'
  | 'trim'
  | 'reframe'
  | 'sound'
  | 'speed'
  | 'grade'
  | 'join'
  | 'cutout'
  | 'relight'
  | 'expand'
  | 'resync'
  | 'product';

/** One pastel per kind of output, as in `theme.css`. Fills only, never text. */
export type Pastel = 'lavender' | 'mint' | 'peach' | 'sky' | 'butter' | 'rose';

export interface Tool {
  readonly id: ToolId;
  readonly label: string;
  /** One line: what it makes. */
  readonly line: string;
  readonly pastel: Pastel;
  readonly icon: IconName;
  readonly href: string;
  /** The Lab mode the link opens, when the tool is a Lab mode. */
  readonly mode?: string;
  /** Words the palette also matches. */
  readonly keywords?: string;
}

export const TOOLS: readonly Tool[] = [
  { id: 'image', label: 'Image', line: 'Pictures from a prompt or a reference', pastel: 'rose', icon: 'image', href: '/app/lab?mode=image', mode: 'image', keywords: 'photo picture still' },
  { id: 'video', label: 'Video', line: 'Clips from text or a start frame', pastel: 'sky', icon: 'video', href: '/app/lab?mode=video', mode: 'video', keywords: 'clip text to video image to video' },
  { id: 'speech', label: 'Speech', line: 'A voice for any script', pastel: 'mint', icon: 'mic', href: '/app/lab?mode=speech', mode: 'speech', keywords: 'tts voiceover text to speech audio' },
  { id: 'voice', label: 'Voice change', line: 'Your recording in another voice', pastel: 'mint', icon: 'audio', href: '/app/lab?mode=voice', mode: 'voice', keywords: 'voice changer clone audio' },
  { id: 'music', label: 'Music', line: 'Tracks and scores from a prompt', pastel: 'butter', icon: 'music', href: '/app/lab?mode=music', mode: 'music', keywords: 'song soundtrack beat' },
  { id: 'lipsync', label: 'Lipsync', line: 'A face that says your audio', pastel: 'peach', icon: 'lipsync', href: '/app/lab?mode=lipsync', mode: 'lipsync', keywords: 'talking photo avatar lip sync' },
  { id: 'dub', label: 'Language swap', line: 'Your clip in another language', pastel: 'lavender', icon: 'languages', href: '/app/lab?mode=dub', mode: 'dub', keywords: 'dub dubbing translate' },
  { id: 'caption', label: 'Caption', line: 'Word-timed captions on your clip', pastel: 'butter', icon: 'captions', href: '/app/lab?mode=caption', mode: 'caption', keywords: 'subtitles cc' },
  { id: 'remix', label: 'Remix', line: 'Swap the subject, keep the shot', pastel: 'rose', icon: 'remix', href: '/app/lab?mode=remix', mode: 'remix', keywords: 'edit swap restyle motion' },
  { id: 'faceswap', label: 'Face swap', line: 'A new face on the person in a clip', pastel: 'sky', icon: 'faceswap', href: '/app/lab?mode=faceswap', mode: 'faceswap', keywords: 'face replace swap' },
  { id: 'influencer', label: 'Influencer', line: 'One face in every post', pastel: 'peach', icon: 'user', href: '/app/lab?mode=influencer', mode: 'influencer', keywords: 'avatar presenter character' },
  { id: 'upscale', label: 'Upscale', line: 'Sharper, larger video', pastel: 'mint', icon: 'upscale', href: '/app/lab?mode=upscale', mode: 'upscale', keywords: '4k enhance resolution' },
  { id: 'cutout', label: 'Remove background', line: 'The subject on a transparent PNG', pastel: 'rose', icon: 'eraser', href: '/app/lab?mode=cutout', mode: 'cutout', keywords: 'cutout transparent png background remover' },
  { id: 'relight', label: 'Relight', line: 'New light on a photo', pastel: 'butter', icon: 'sun', href: '/app/lab?mode=relight', mode: 'relight', keywords: 'lighting golden hour studio neon' },
  { id: 'expand', label: 'Expand', line: 'A photo extended to a new frame', pastel: 'sky', icon: 'expand', href: '/app/lab?mode=expand', mode: 'expand', keywords: 'outpaint extend uncrop aspect ratio' },
  { id: 'trim', label: 'Trim', line: 'The part of a clip you want', pastel: 'sky', icon: 'scissors', href: '/app/lab?mode=trim', mode: 'trim', keywords: 'cut shorten clip' },
  { id: 'reframe', label: 'Reframe', line: 'A clip in 9:16, 1:1, 4:5 or 16:9', pastel: 'lavender', icon: 'crop', href: '/app/lab?mode=reframe', mode: 'reframe', keywords: 'resize aspect ratio crop vertical' },
  { id: 'sound', label: 'Sound', line: 'A clip’s sound as an MP3, or the clip muted', pastel: 'mint', icon: 'audio', href: '/app/lab?mode=sound', mode: 'sound', keywords: 'extract audio mp3 mute remove sound' },
  { id: 'speed', label: 'Speed', line: 'A clip at 0.5x to 2x, pitch kept', pastel: 'butter', icon: 'zap', href: '/app/lab?mode=speed', mode: 'speed', keywords: 'slow motion fast forward' },
  { id: 'grade', label: 'Colour look', line: 'A colour preset on a clip', pastel: 'peach', icon: 'filter', href: '/app/lab?mode=grade', mode: 'grade', keywords: 'grade color colour filter vhs film' },
  { id: 'join', label: 'Join clips', line: 'Up to ten clips in one, a track under them', pastel: 'rose', icon: 'layers', href: '/app/lab?mode=join', mode: 'join', keywords: 'merge combine concat stitch' },
  { id: 'resync', label: 'Lip re-sync', line: 'One frame of your clip speaks new audio', pastel: 'peach', icon: 'lipsync', href: '/app/lab?mode=resync', mode: 'resync', keywords: 'lip sync redub new audio mouth' },
  { id: 'product', label: 'Product avatar', line: 'A person with your product, talking', pastel: 'peach', icon: 'box', href: '/app/lab?mode=product', mode: 'product', keywords: 'ugc ad spokesperson presenter holding product' },
  { id: 'lab', label: 'Create', line: 'Compare up to six models on one prompt', pastel: 'lavender', icon: 'lab', href: '/app/lab', keywords: 'lab compare models run' },
];

export const TOOLS_BY_ID: ReadonlyMap<ToolId, Tool> = new Map(TOOLS.map((tool) => [tool.id, tool]));

/** Lab run kinds that belong to another tool's card: a talking photo is Lipsync, a restyle Remix. */
const MODE_ALIASES: Readonly<Record<string, ToolId>> = { avatar: 'lipsync', edit: 'remix' };

/** The tool a Lab mode belongs to. A plain Lab, or a mode no card names, is the Lab. */
export function toolForMode(mode: string | null): Tool {
  const lab = TOOLS_BY_ID.get('lab') as Tool;
  if (mode === null || mode === '') return lab;
  const alias = MODE_ALIASES[mode];
  if (alias) return TOOLS_BY_ID.get(alias) as Tool;
  return TOOLS.find((tool) => tool.mode === mode) ?? lab;
}

/**
 * A menu in the top bar: its tools, and the featured models of its catalog kinds. It opens on
 * hover or focus; the label itself opens `href`.
 */
export interface BarGroup {
  readonly id: 'image' | 'video' | 'audio';
  readonly label: string;
  readonly href: string;
  readonly icon: IconName;
  readonly pastel: Pastel;
  readonly tools: readonly ToolId[];
  readonly kinds: readonly string[];
  /** The loop in the menu's media column. */
  readonly media: ToolId;
}

export const BAR_GROUPS: readonly BarGroup[] = [
  { id: 'image', label: 'Image', href: '/app/lab?mode=image', icon: 'image', pastel: 'rose', tools: ['image', 'remix', 'faceswap', 'influencer', 'cutout', 'relight', 'expand'], kinds: ['image'], media: 'image' },
  { id: 'video', label: 'Video', href: '/app/lab?mode=video', icon: 'video', pastel: 'sky', tools: ['video', 'lipsync', 'resync', 'product', 'upscale', 'caption', 'dub', 'trim', 'reframe', 'join'], kinds: ['video'], media: 'video' },
  { id: 'audio', label: 'Audio', href: '/app/lab?mode=speech', icon: 'audio', pastel: 'mint', tools: ['speech', 'voice', 'music'], kinds: ['speech', 'music'], media: 'voice' },
];

/**
 * Tools the top bar also shows on their own, after the menus. `hideBelow` is the width in rem
 * under which the item leaves the bar; it stays in its menu and in the palette.
 */
export const BAR_TOOLS: readonly { readonly id: ToolId; readonly hideBelow?: 80 | 90 | 100 }[] = [
  { id: 'lipsync', hideBelow: 80 },
  { id: 'remix', hideBelow: 80 },
  { id: 'faceswap', hideBelow: 80 },
  { id: 'influencer', hideBelow: 90 },
  { id: 'caption', hideBelow: 90 },
  { id: 'upscale', hideBelow: 90 },
  { id: 'dub', hideBelow: 100 },
];

/** A sidebar entry. `covers` lists other screens that light it. */
export interface NavItem {
  readonly id: string;
  readonly label: string;
  readonly href: string;
  readonly icon: IconName;
  readonly pastel?: Pastel;
  readonly covers?: readonly string[];
  /** The Lab mode it opens, matched against `?mode=` in the browser. */
  readonly mode?: string;
  readonly keywords?: string;
}

export interface NavGroup {
  readonly id: string;
  readonly label: string;
  readonly items: readonly NavItem[];
}

const toolItem = (id: ToolId): NavItem => {
  const tool = TOOLS_BY_ID.get(id) as Tool;
  return {
    id: tool.mode ? `lab-${tool.mode}` : tool.id,
    label: tool.label,
    href: tool.href,
    icon: tool.icon,
    pastel: tool.pastel,
    mode: tool.mode,
    keywords: tool.keywords,
  };
};

/**
 * Every signed-in screen, by group. The top bar shows Explore and the tools; the sidebar shows the
 * rest. Settings, security and admin are in the account menu.
 */
export const NAV_GROUPS: readonly NavGroup[] = [
  {
    id: 'create',
    label: 'Create',
    items: [
      { id: 'explore', label: 'Home', href: '/app', icon: 'explore', keywords: 'explore home start' },
      { ...toolItem('lab'), id: 'lab' },
      { id: 'apps', label: 'Apps', href: '/app/apps', icon: 'layers', keywords: 'one click effects camera moves presets headshot try on' },
      toolItem('image'),
      toolItem('video'),
      toolItem('speech'),
      toolItem('voice'),
      toolItem('music'),
      toolItem('lipsync'),
      toolItem('dub'),
      toolItem('caption'),
      toolItem('remix'),
      toolItem('faceswap'),
      toolItem('influencer'),
      toolItem('product'),
      toolItem('resync'),
      toolItem('upscale'),
    ],
  },
  {
    id: 'productions',
    label: 'Productions',
    items: [
      { id: 'productions', label: 'Productions', href: '/app/productions', icon: 'film', covers: ['production'], keywords: 'series episode micro-drama skit ad music video explainer trailer storyboard script timeline' },
    ],
  },
  {
    id: 'shorts',
    label: 'Shorts',
    items: [
      { id: 'create', label: 'Make a short', href: '/app/create', icon: 'clapper', keywords: 'website prompt csv video' },
      { id: 'studio', label: 'Studio', href: '/app/studio', icon: 'film', keywords: 'character swap clone green screen' },
      { id: 'influencers', label: 'Presenters', href: '/app/influencers', icon: 'user', keywords: 'influencers ai presenter talking head' },
      { id: 'turbo', label: 'Turbo', href: '/app/turbo', icon: 'zap', keywords: 'review queue suggestions' },
      { id: 'trends', label: 'Trends', href: '/app/trends', icon: 'trending', keywords: 'what to make today' },
    ],
  },
  {
    id: 'publish',
    label: 'Publish',
    items: [
      { id: 'dashboard', label: 'Dashboard', href: '/app/dashboard', icon: 'dashboard', keywords: 'overview setup' },
      { id: 'posts', label: 'Posts', href: '/app/posts', icon: 'send', covers: ['import'], keywords: 'publish import csv' },
      { id: 'calendar', label: 'Calendar', href: '/app/calendar', icon: 'calendar', keywords: 'schedule' },
      { id: 'automations', label: 'Automations', href: '/app/automations', icon: 'repeat', keywords: 'autopilot' },
      { id: 'accounts', label: 'Accounts', href: '/app/accounts', icon: 'at', keywords: 'tiktok instagram youtube vicevox connect' },
      { id: 'analytics', label: 'Analytics', href: '/app/analytics', icon: 'chart', keywords: 'views stats' },
      { id: 'approvals', label: 'Approvals', href: '/app/approvals', icon: 'check-circle', keywords: 'review client' },
    ],
  },
  {
    id: 'library',
    label: 'Library',
    items: [
      { id: 'cast', label: 'Cast', href: '/app/cast', icon: 'sparkles', keywords: 'elements characters locations props products voices @' },
      { id: 'assets', label: 'Assets', href: '/app/assets', icon: 'folder', keywords: 'files media uploads' },
      { id: 'generations', label: 'Generations', href: '/app/generations', icon: 'layers', keywords: 'suggestions queue' },
    ],
  },
];

/** The account menu's links, also searchable in the palette. */
export const ACCOUNT_LINKS: readonly NavItem[] = [
  { id: 'settings', label: 'Settings', href: '/app/settings', icon: 'settings', keywords: 'team members' },
  { id: 'billing', label: 'Billing', href: '/app/settings/billing', icon: 'card', keywords: 'invoices balance top up' },
  { id: 'developers', label: 'API keys', href: '/app/settings/developers', icon: 'key', keywords: 'developers mcp cli token' },
  { id: 'security', label: 'Security', href: '/app/security', icon: 'shield', keywords: 'password two-factor totp' },
];
