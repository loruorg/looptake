/**
 * English copy for the translated pages (home, pricing, models, 404) and the shared chrome (nav,
 * footer, language switcher). The other languages are typed against this file, so a key missing
 * from one of them fails `npm run check`; `test/lib/i18n.test.ts` checks the keyed records and the
 * `{placeholders}`.
 *
 * Placeholders are `{name}`, filled by `fmt`. Links inside FAQ answers use the prose grammar,
 * `[words]({href})`, with the href passed in so it points at the reader's language.
 *
 * Product feature names stay in English in every language: Lab, Compare, Draft, Finish, Director,
 * Looks, Twist meter, Cast & Sets, Brief. Model names and prices are never translated. "UGC" stays
 * as it is.
 */

import { SHOWCASE } from '../data/showcase';
import { BROWSER_TOOLS } from '../data/freeTools';
import { FOOTER_SECTIONS, HEADER_LINKS, HEADER_SECTIONS } from '../data/nav';

const record = <T, V>(items: readonly T[], key: (item: T) => string, value: (item: T) => V): Record<string, V> =>
  Object.fromEntries(items.map((item) => [key(item), value(item)]));

export const en = {
  common: {
    skip: 'Skip to the main content',
    home: 'Home',
    perMonth: '/mo',
    yes: 'Yes',
    no: 'No',
    unlimited: 'Unlimited',
    remake: 'Remake this',
    openLab: 'Open the Lab',
    seePricing: 'See pricing',
    startFree: 'Start free',
    seconds: '{n} s',
    secondsRange: '{lo} to {hi} s',
    /** A clip's length and tier: "5 s · 720p". */
    clipSpec: '{seconds} s · {tier}',
    anySize: 'Any size',
  },

  units: {
    second: 'per second',
    image: 'per image',
    megapixel_second: 'per megapixel-second',
    thousand_characters: 'per 1,000 characters',
    minute: 'per minute',
    track: 'per track',
    from: 'from {price} {unit}',
  },

  kinds: {
    video: 'Video',
    image: 'Image',
    edit: 'Video edit',
    avatar: 'Talking photo',
    upscale: 'Upscale',
    speech: 'Speech',
    transcription: 'Transcription',
    music: 'Music',
  },

  caps: {
    upTo: 'Up to {size}',
    sound: 'Sound',
    firstFrame: 'First frame',
    lastFrame: 'Last frame',
    referenceOne: '{n} reference',
    referenceMany: '{n} references',
    byToken: 'Billed by token',
    voiceOne: '{n} voice',
    voiceMany: '{n} voices',
    cloning: 'Voice cloning',
    multiSpeaker: 'Multi-speaker',
    instructions: 'Delivery instructions',
    timestamps: 'Timestamps',
    diarization: 'Speaker labels',
    multilingual: 'Multilingual',
    estimated: 'Estimated price',
  },

  nav: {
    brand: '{site} home',
    main: 'Main',
    mainMobile: 'Main, mobile',
    menu: 'Menu',
    signIn: 'Sign in',
    startFree: 'Start free',
    account: 'Account',
    github: 'GitHub',
    /** The groups in the header, in order: each link's label and blurb. */
    header: HEADER_SECTIONS.map((s) => ({ label: s.label, links: s.links.map((l) => ({ label: l.label, blurb: l.blurb ?? '' })) })),
    /** Free tools and pricing. */
    links: HEADER_LINKS.map((l) => l.label),
  },

  footer: {
    sections: FOOTER_SECTIONS.map((s) => ({ label: s.label, links: s.links.map((l) => l.label) })),
    nav: 'Footer',
    promise: 'An AI studio for video series and ads.',
    /** One plain line, with a link to the code. */
    openSource: 'Looptake is open source and can run on your own server.',
    rights: '© {years} {site}. All rights reserved.',
    terms: 'Terms',
    privacy: 'Privacy',
    github: 'Looptake on GitHub',
    ctaTitle: 'Start on the Free plan.',
    ctaLede: 'It includes every model. You do not need a card.',
    start: 'Start free',
  },

  language: {
    label: 'Language',
    /** Shown to a visitor whose browser prefers this language, written in this language. */
    suggest: 'This page is also in English.',
    switch: 'Read it in English',
    dismiss: 'Dismiss',
  },

  home: {
    title: 'Looptake: AI video studio for series, ads and clips',
    description:
      'Looptake makes AI video series with the same characters in every episode. It takes a script to a finished cut and posts it through ViceVox.',
    hero: {
      title: 'Cast your {cast} characters in an AI {feeds} video series.',
      lede: 'Save a character once and it looks the same in every episode. Looptake takes your script to a finished cut and posts it through ViceVox.',
      start: 'Start free',
      reel: 'Clips made with Looptake',
      /** The start bar: the format picker's name, the formats by template id, and the question. */
      format: 'Format',
      formats: {
        'micro-drama': 'Micro-drama',
        'series-episode': 'Series episode',
        'character-skit': 'Character skit',
        'music-video': 'Music video',
        'ugc-ad': 'UGC ad',
        explainer: 'Explainer',
      },
      idea: 'What happens in episode one?',
    },
    sound: {
      label: 'Sound',
      hint: 'Tap a clip for sound.',
    },
    mascots: {
      title: 'Anime characters in the real world.',
      lede: 'Each clip started from character sheets and one prompt. The characters match their sheets in every shot.',
      cta: 'Film your character',
    },
    viral: {
      title: 'Short clips from one prompt.',
      lede: 'Each clip here came from one written prompt. Nobody filmed anything.',
    },
    ads: {
      title: 'Ads from a product photo.',
      lede: 'Add a product photo. Looptake writes ten hooks and cuts a UGC ad for each feed size. People made by AI are labelled as AI.',
      cta: 'Make UGC ads',
    },
    moves: {
      title: 'Camera moves as presets.',
      lede: '{count} moves, from crash zoom to bodycam. We tested each one on real clips before we listed it.',
      cta: 'All camera moves',
    },
    stage: {
      idea: 'Two thieves steal a glowing blue diamond. In the van, it hatches into a dragon.',
      board: 'Storyboard',
      shot: 'Play from shot {n}',
      note: '“Not a diamond”: one idea, two character sheets, six shots. Made with AI.',
    },
    agent: {
      title: 'Let your agent direct.',
      lede: 'Connect Claude, Cursor or any MCP client. It starts the production, runs each stage and waits for your approval.',
      cta: 'Connect an agent',
      ask: 'Make episode 2 with Mara and Juno. Stop at the storyboard.',
      reply: 'The storyboard is ready. Approve it and I shoot the takes.',
      example: 'Example',
    },
    redo: {
      title: 'Change one line. Reshoot one shot.',
      lede: 'The script, cast, storyboard and edit are separate stages. Edit a line, and only the shots it changes run again.',
      cta: 'See productions',
      /** Shots 2, 3 and 4: the middle line as it was, then as it is now. */
      lines: {
        before: 'Juno shouts: “Get out, now!”',
        old: 'Mara lifts the stone.',
        now: 'Mara runs for the shutter.',
        after: 'She jumps to the next roof.',
      },
    },
    tools: {
      title: 'Free tools.',
      lede: 'These run in your browser. No account, no upload.',
      cta: 'All free tools',
      names: record(BROWSER_TOOLS, (tool) => tool.slug, (tool) => tool.name),
    },
    faqTitle: 'Questions',
    faq: [
      {
        q: 'What is Looptake?',
        a: 'An AI video studio for series, ads and music videos. It takes a script to a finished cut on {count} models from {labs} labs, and posts it through ViceVox.',
      },
      {
        q: 'Do you use credits?',
        a: 'Yes. Each plan has credits every month, and a failed job costs nothing. See [pricing]({pricingHref}).',
      },
      {
        q: 'How do characters stay the same?',
        a: 'Save a character, a place or a prop as an Element once. Write @ and its name in a prompt, and every shot uses the same sheet.',
      },
      {
        q: 'Do I own what I make?',
        a: 'Yes. Paid plans include commercial use with no watermark. We do not train models on your content.',
      },
      {
        q: 'What does a failed job cost?',
        a: 'Nothing. You can also cancel a job while it runs.',
      },
      {
        q: 'Can I export my work?',
        a: 'Yes: MP4, audio stems, the project as JSON and the timeline.',
      },
      {
        q: 'Can my agent use Looptake?',
        a: 'Yes. Every action is in the REST API, the CLI and the MCP server. See [the developer docs](/developers).',
      },
    ],
  },

  pricing: {
    title: 'Looptake pricing: monthly credits for AI video and images',
    description:
      'Looptake plans from {price} a month billed yearly. Monthly credits for every image, video and voice model. Every job shows its credits before it runs.',
    heading: 'Half the price.',
    /** Under the heading, small and faint. `{date}` is the day of the comparison. */
    compared: 'Based on a price comparison on {date}.',
    lede: 'Every dollar gets you twice the image and video generations it gets you on Higgsfield. Each job shows its credits before it runs. A failed job costs nothing.',
    audience: { label: 'Plans for', individual: 'Individual', business: 'Business' },
    period: { label: 'Billing', monthly: 'Monthly', yearly: 'Yearly', save: 'Save up to {pct}%' },
    /** One line per plan, keyed by plan id. Plan names are product names and stay in English. */
    plans: {
      free: 'Try every model.',
      starter: 'Your first series.',
      plus: 'A show every week.',
      ultra: 'Posting every day.',
      team: 'One pool for the whole team.',
      scale: 'Studios and agencies.',
      enterprise: 'Your terms, your credits.',
    },
    popular: 'Most popular',
    perMonth: '/mo',
    perSeat: '/seat/mo',
    billedYearly: 'Billed yearly',
    billedMonthly: 'Billed monthly',
    custom: 'Custom',
    /** `{n}` is the credits. */
    credits: '{n} credits a month',
    creditsSeat: '{n} credits a month per seat',
    creditsCustom: 'Credits set for your team',
    about: 'That is about',
    /** Keyed by reference job id. `{n}` is the count. */
    jobs: {
      video: '{n} videos, 10 s, 720p, with sound',
      short: '{n} videos, 5 s, 720p, with sound',
      image: '{n} images, 1K',
    },
    parallel: 'Jobs at once: {n}',
    parallelSeat: 'Jobs at once: {n} per seat, up to {max}',
    seats: '{min} to {max} seats',
    features: {
      free: ['Every model', 'Watermark on exports', 'No API keys'],
      paid: ['Commercial use, no watermark', 'API, MCP and CLI', 'Your own provider keys', 'Posting through ViceVox'],
      team: ['One shared credit pool', 'Roles and approvals', 'White label'],
      scale: ['Priority queue', 'Unused first-month credits roll over once'],
      enterprise: ['Any number of seats', 'Invoice billing'],
    },
    start: 'Start free',
    choose: 'Choose {plan}',
    contact: 'Contact sales',
    faqTitle: 'Pricing questions',
    faq: [
      {
        q: 'How do credits work?',
        a: 'Each plan gives credits every month. Every job shows its credits before it runs. A 10-second 720p video with sound is {video} credits. A 1K image is about {image}.',
      },
      { q: 'Do credits roll over?', a: 'No. Credits reset each month. On Scale, unused credits from the first month roll over once.' },
      {
        q: 'Can I buy more credits?',
        a: 'No top-ups and no credit packs. Move up a plan, use your own provider keys, or wait for the reset.',
      },
      { q: 'Can I use my own provider keys?', a: 'Yes, on every paid plan. Jobs on your own keys use no credits.' },
      { q: 'What does a failed job cost?', a: 'Nothing. You get the credits back. You can also cancel a job while it runs.' },
      { q: 'Can I cancel any time?', a: 'Yes. Your plan runs to the end of the period you paid for, then stops.' },
      {
        q: 'How do business plans work?',
        a: 'Team and Scale price by the seat. Every seat adds credits and jobs at once to one pool the whole team shares.',
      },
    ],
    close: {
      title: 'Start free. Pick a plan later.',
      lede: 'The Free plan gives {n} credits a month on every model. No card.',
    },
  },

  notFound: {
    title: 'Page not found on Looptake',
    description:
      'That page is not here. It may have moved or never existed. Go to the Looptake home page, the AI video generator, pricing, free tools, the blog or the FAQ.',
    heading: 'Page not found',
    lede: 'This page moved or never existed.',
    make: 'Make a video',
    try: 'Try one of these',
    links: [
      { title: 'AI video generator', blurb: 'One idea in, a finished video out.' },
      { title: 'How it works', blurb: 'From prompt to posted video.' },
      { title: 'Pricing', blurb: 'Monthly credits on every model.' },
      { title: 'For agencies', blurb: 'Client workspaces and white label.' },
      { title: 'Free tools', blurb: 'Hook analyzer, caption checker and more.' },
      { title: 'Blog', blurb: 'Hooks, formats and posting.' },
      { title: 'Developers', blurb: 'API, CLI and MCP.' },
      { title: 'FAQ', blurb: 'Short answers.' },
    ],
  },

  /** Showcase clip titles and hooks, keyed by slug. A clip with no translation shows English. */
  showcase: record(SHOWCASE, (c) => c.slug, (c) => ({ title: c.title, hook: c.hook })),
};

export type Dict = typeof en;
