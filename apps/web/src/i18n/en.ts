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
import { CATALOG } from '../data/catalog.gen';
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
    /** Pricing. */
    links: HEADER_LINKS.map((l) => l.label),
  },

  footer: {
    sections: FOOTER_SECTIONS.map((s) => ({ label: s.label, links: s.links.map((l) => l.label) })),
    nav: 'Footer',
    promise: 'The AI video studio.',
    /** One plain line, with a link to the code. */
    openSource: 'Looptake is open source and can run on your own server.',
    rights: '© {years} {site}. All rights reserved.',
    terms: 'Terms',
    privacy: 'Privacy',
    github: 'Looptake on GitHub',
    ctaTitle: 'Make the next one.',
    ctaLede: 'Free to start. No card. No credits.',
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
    title: 'Looptake: AI video studio for clips, ads and series',
    description:
      'Make video people stop scrolling for. Every top AI model, the same characters in every shot, cuts on the beat and posting, in one studio. Start free.',
    hero: {
      title: 'Stop the scroll.',
      lede: 'AI video that hits in the first second.',
      start: 'Start free',
      reel: 'Clips made with Looptake',
    },
    sound: {
      label: 'Sound',
      hint: 'Tap a clip for sound.',
    },
    mascots: {
      title: 'Anime. In real life.',
      lede: 'Your character in your kitchen, shot on a phone. One sheet, one prompt.',
      cta: 'Make one',
    },
    viral: {
      title: 'Built to go viral.',
      lede: 'One prompt each. No camera, no crew, no reshoots.',
    },
    price: {
      title: 'Half the price.',
      lede: 'Every top model. No credits. A failed job costs nothing.',
      cta: 'See pricing',
    },
    ads: {
      title: 'Ads that look like posts.',
      lede: 'UGC ads, product promos and ten hooks for one product, cut for every feed. AI-made people stay labelled as AI.',
      cta: 'Make UGC ads',
    },
    moves: {
      title: 'Every camera move. One click.',
      lede: 'Crash zoom, whip pan, orbit, bodycam. Each one tested on real clips.',
      cta: 'All camera moves',
    },
    faqTitle: 'Questions',
    faq: [
      {
        q: 'What is Looptake?',
        a: 'An AI video studio for clips, ads, series and music videos. Write it, cast it, shoot it on every top model, cut it and post it.',
      },
      {
        q: 'Do you use credits?',
        a: 'No. A Cloud plan has a usage bar that resets every month. Jobs on the unlimited models never count against it. See [pricing]({pricingHref}).',
      },
      {
        q: 'What happens when my usage runs out?',
        a: 'Run on an unlimited model, use your own provider keys, move up a plan, or wait for the reset. There is no overage and no top-up.',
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
    title: 'Looptake pricing: AI video plans with no credits',
    description:
      'Looptake Cloud plans from {price} a month billed yearly, with a usage bar, unlimited relaxed models and no credits. Or self-host Looptake free with your own keys.',
    heading: 'Plans. No credits. Ever.',
    lede: 'Each plan has a usage bar that resets every month. Unlimited models never count against it, and a failed job costs nothing. Or self-host free with your own keys.',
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
      enterprise: 'Your terms, your budget.',
    },
    popular: 'Most popular',
    perMonth: '/mo',
    perSeat: '/seat/mo',
    billedYearly: 'Billed yearly',
    billedMonthly: 'Billed monthly',
    custom: 'Custom',
    about: 'About this much a month',
    aboutSeat: 'About this much a month, per seat',
    /** Keyed by reference job id. `{n}` is the count. */
    jobs: {
      'seedance-25': '{n} × Seedance 2.5 clip (5 s, 480p)',
      'seedance-20-fast': '{n} × Seedance 2.0 Fast clip (5 s, 720p)',
      banana: '{n} × Nano Banana 2.1 image (1K)',
    },
    unlimited: 'Unlimited, relaxed queue, fair use',
    unlimitedNone: 'No unlimited models',
    parallel: 'Jobs at once: {n}',
    parallelSeat: 'Jobs at once: {n} per seat, up to {max}',
    seats: '{min} to {max} seats',
    features: {
      free: ['Every model', 'Watermark on exports', 'No API keys'],
      paid: ['Commercial use, no watermark', 'API, MCP and CLI', 'Your own provider keys', 'Cloud Connect for your own server', 'Posting through ViceVox'],
      team: ['One shared usage pool', 'Roles and approvals', 'White label'],
      scale: ['Priority queue', 'Unused first-month usage rolls over once'],
      enterprise: ['A budget set for your team', 'Any number of seats', 'Invoice billing'],
    },
    start: 'Start free',
    choose: 'Choose {plan}',
    contact: 'Contact sales',
    selfHost: {
      name: 'Self-host',
      price: 'Free forever',
      blurb: 'Your server, your keys.',
      points: ['Every feature', 'Any provider: OpenRouter, fal, Replicate, direct APIs, a local GPU', 'No limits, unlimited seats', 'AGPL-3.0, one Docker image'],
      cta: 'Self-host Looptake',
    },
    compare: {
      title: 'Looptake and Higgsfield, side by side',
      lede: 'Higgsfield figures are from its pricing page and help center, read on {date}. Monthly price first, then the price a month billed yearly.',
      us: 'Looptake',
      them: 'Higgsfield',
      sources: 'Sources',
      /** Row labels, in order. */
      rows: {
        entry: 'Entry plan',
        mid: 'Mid plan',
        top: 'Top individual plan',
        team: 'Team, per seat',
        scale: 'Scale, per seat',
        usage: 'How usage works',
        unlimited: 'Unlimited',
        agents: 'Through MCP and CLI',
        failed: 'A failed job',
        cancel: 'Cancel a running job',
        training: 'Training on your content',
      },
      /** `{m}` monthly, `{y}` yearly a month. */
      price: '{m}, or {y} yearly',
      ours: {
        usage: 'A usage bar that resets every month. No credits.',
        unlimited: 'Relaxed queue, fair use, in the app, the API and MCP',
        agents: 'Same plan, same unlimited queue',
        failed: 'Costs nothing',
        cancel: 'Yes',
        training: 'Never',
      },
      theirs: {
        top: '{m}, or {y} yearly, for 3,000 credits',
        usage: 'Credits that reset each cycle with no rollover. Credit packs expire in 90 days.',
        unlimited: 'Selected models for set periods, web only, standard queue',
        agents: 'MCP and CLI always use credits',
        failed: 'Refunded for most models',
        cancel: 'Only while queued',
        training: 'Allowed unless you delete it, except on Enterprise',
      },
    },
    faqTitle: 'Pricing questions',
    faq: [
      { q: 'Are there credits?', a: 'No. Each plan has a usage bar that resets every month. You never buy, count or lose credits.' },
      {
        q: 'What does unlimited mean?',
        a: 'Jobs on the unlimited models never count against your usage. They run in a relaxed queue, one at a time, after normal jobs. Fair use: after {images} images or {video} video drafts in a day, relaxed jobs wait {wait} minutes between runs.',
      },
      {
        q: 'What happens when my usage runs out?',
        a: 'Run on an unlimited model, use your own provider keys, move up a plan, or wait for the reset. There is no overage and no top-up.',
      },
      { q: 'Can I use my own provider keys?', a: 'Yes, on every paid plan. Jobs on your own keys never count against your usage.' },
      { q: 'Can I cancel any time?', a: 'Yes. Your plan runs to the end of the period you paid for, then stops.' },
      { q: 'What does a failed job cost?', a: 'Nothing. You can also cancel a job while it runs.' },
      {
        q: 'How do business plans work?',
        a: 'Team and Scale price by the seat. Every seat adds usage and jobs at once to one pool the whole team shares.',
      },
      {
        q: 'Is self-hosting really free?',
        a: 'Yes. Looptake is AGPL-3.0. Run it on your server with your own keys: no plan, no limits, no billing. See [self-host]({openSourceHref}).',
      },
      {
        q: 'Can my self-hosted server use Cloud features?',
        a: 'Yes. With a Looptake Cloud key from any paid plan, your server can use pooled model prices and the unlimited queue.',
      },
    ],
    close: {
      title: 'Start free. Pick a plan later.',
      lede: 'The Free plan runs every model. No card.',
    },
  },

  models: {
    title: 'AI image, video and audio models and their prices',
    description:
      'Browse {count} AI image, video and audio models from {labs} labs: what each one is best for, what it can do and what it costs. Self-host or use Looptake Cloud.',
    kicker: 'Models',
    heading: '{count} models. Every price on the page.',
    lede: 'Every model in Looptake, with what it does best and its provider price per tier. Bring your own keys or use Looptake Cloud.',
    pricing: 'Pricing',
    listName: 'AI models on Looptake',
    all: 'All models',
    filter: 'Filter models',
    search: 'Search models',
    placeholder: 'Search by name, lab or use',
    sort: 'Sort',
    sorts: { featured: 'Featured first', price: 'Lowest price first', priceDesc: 'Highest price first', name: 'Name' },
    kind: 'Kind',
    allKinds: 'All',
    tags: 'Tags',
    count: '{shown} of {total} models',
    total: '{count} models',
    empty: 'No model matches. Clear a filter to see more.',
    from: 'from',
    tiers: 'Price per tier',
    capabilities: 'Capabilities',
    job: '{job} from {price}',
    oneImage: '1 image',
    run: 'Run in the Lab',
    runLabel: 'Run {model} in the Lab',
    details: 'Details',
    detailsLabel: '{model} details',
    /** Model pages are in English; each card says so in the reader's language. */
    englishNote: 'Model pages are in English.',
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
      { title: 'Pricing', blurb: 'Plans with no credits, and free self-hosting.' },
      { title: 'For agencies', blurb: 'Client workspaces and white label.' },
      { title: 'Free tools', blurb: 'Hook analyzer, caption checker and more.' },
      { title: 'Blog', blurb: 'Hooks, formats and posting.' },
      { title: 'Developers', blurb: 'API, CLI and MCP.' },
      { title: 'FAQ', blurb: 'Short answers.' },
    ],
  },

  /** Catalog tags, for the filter chips on /models. */
  tags: record(
    [...new Set(CATALOG.models.flatMap((m) => m.tags))],
    (t) => t,
    (t) => (t.charAt(0).toUpperCase() + t.slice(1)).replace(/-/g, ' '),
  ),

  /** Showcase clip titles and hooks, keyed by slug. A clip with no translation shows English. */
  showcase: record(SHOWCASE, (c) => c.slug, (c) => ({ title: c.title, hook: c.hook })),

  /** Each model's best-for line, keyed by catalog id. A model with no translation shows English. */
  bestFor: record(
    CATALOG.models.filter((m) => m.bestFor),
    (m) => m.id,
    (m) => m.bestFor ?? '',
  ),
};

export type Dict = typeof en;
