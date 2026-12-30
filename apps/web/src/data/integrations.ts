/**
 * Looptake inside other tools: one page each at `/integrations/<slug>`. Each fact here is a fact of
 * the package. Body text accepts the `[words](/path)` link grammar.
 */

interface Row {
  readonly name: string;
  readonly text: string;
}

export interface Integration {
  readonly slug: string;
  /** The other tool. */
  readonly tool: string;
  /** The `<title>` and the meta description. */
  readonly title: string;
  readonly description: string;
  readonly heading: string;
  readonly lede: string;
  /** One line for the card on `/integrations`. */
  readonly blurb: string;
  /** The package or its source, outside this site. The first one is the main button. */
  readonly links: readonly { readonly href: string; readonly label: string }[];
  readonly setup: readonly { readonly title: string; readonly body: string }[];
  /** Commands and names to copy, under the steps. */
  readonly code?: readonly { readonly title: string; readonly code: string }[];
  readonly tables: readonly {
    readonly title: string;
    readonly lede?: string;
    readonly head: readonly [string, string];
    readonly rows: readonly Row[];
  }[];
  readonly example: {
    readonly title: string;
    readonly lede: string;
    readonly steps: readonly { readonly title: string; readonly body: string }[];
  };
  readonly limits: readonly string[];
  readonly image?: { readonly src: string; readonly alt: string; readonly width: number; readonly height: number };
}

export const INTEGRATIONS: readonly Integration[] = [
  {
    slug: 'n8n',
    tool: 'n8n',
    title: 'Looptake for n8n: AI video nodes for workflows',
    description:
      'n8n nodes for Looptake, the open-source AI video studio. Make clips, images, speech, captions and whole videos in a workflow, on your server or in the cloud.',
    heading: 'AI video in your n8n workflows',
    lede: 'Two community nodes for n8n. One makes clips, images, speech, music and whole videos. The other starts a workflow when a file is ready.',
    blurb: 'Nodes that make clips, images, speech, captions and whole videos, and a trigger for finished files.',
    links: [
      { href: 'https://www.npmjs.com/package/n8n-nodes-looptake', label: 'n8n-nodes-looptake on npm' },
      { href: 'https://github.com/loruorg/n8n-nodes-looptake', label: 'Source on GitHub' },
    ],
    setup: [
      {
        title: 'Install the nodes',
        body: 'In n8n, open Settings, then Community nodes, then Install. Enter n8n-nodes-looptake. n8n 3 needs N8N_UNVERIFIED_PACKAGES_ENABLED=true until n8n has verified the package.',
      },
      {
        title: 'Create an API key',
        body: 'In Looptake, open Settings, then Developers. Give the key generations:read, generations:write and assets:write. The trigger also needs webhooks:write. Keys come with [your own server](/developers/docs/self-host) and with every [paid plan](/pricing).',
      },
      {
        title: 'Add the credential',
        body: 'In n8n, make a Looptake API credential with the key. For your own server, set the API URL to its address and /api/v1.',
      },
    ],
    code: [
      { title: 'Package', code: 'n8n-nodes-looptake' },
      { title: 'API URL of your own server', code: 'https://studio.example.com/api/v1' },
    ],
    tables: [
      {
        title: 'What the Looptake node does',
        lede: 'It waits for the result and gives the file to the next node. An AI agent in n8n can use it as a tool.',
        head: ['Operation', 'Result'],
        rows: [
          { name: 'Video: Generate', text: 'A clip from a prompt, with a first frame, a last frame or reference pictures if you want' },
          { name: 'Video: Add Captions', text: 'Your clip with captions timed to each word, in ten styles' },
          { name: 'Image: Generate', text: 'One to eight images from a prompt, also with reference pictures' },
          { name: 'Audio: Generate Speech', text: 'A recording of your text' },
          { name: 'Audio: Generate Music', text: 'A track from a description' },
          { name: 'Production: Create', text: 'A whole video from one idea. It can stop for your approval after each stage' },
          { name: 'App: Run', text: 'The result of a one-click [app](/apps) or [effect](/effects)' },
          { name: 'File: Upload', text: 'A file in your asset library, with its URL' },
        ],
      },
      {
        title: 'What starts a workflow',
        lede: 'The Looptake Trigger makes its own webhook, checks each signature and removes the webhook when you stop the workflow. n8n needs a public https address for it.',
        head: ['Event', 'Starts when'],
        rows: [
          { name: 'File Ready', text: 'An image, a clip or a recording is ready' },
          { name: 'Video Rendered', text: 'A video of a format, such as a slideshow or a talking head, is ready' },
          { name: 'Post Published, Post Failed', text: 'A post reached an account, or none' },
          { name: 'Credits Used', text: 'The team used 80% or 100% of its credits' },
        ],
      },
    ],
    example: {
      title: 'Example: a captioned clip from a photo',
      lede: 'The picture above is a finished run of it. The template is in the repository, ready to import.',
      steps: [
        { title: 'A form takes a photo', body: 'The n8n form asks for the photo and for what should happen in the clip.' },
        { title: 'Looptake makes the clip', body: 'Video: Generate takes the photo as the first frame and the text as the prompt.' },
        { title: 'Looptake adds the captions', body: 'Video: Add Captions takes the clip from the node before it and times the captions to each spoken word.' },
        { title: 'The next node sends it on', body: 'The file is in the binary field data. Google Drive, Slack, Telegram and other nodes take it from there.' },
      ],
    },
    limits: [
      'Jobs take the credits of your plan, as in the app. Your own server has no limits.',
      'Cloud models fetch pictures by URL, so your own server needs [storage that the internet can reach](/developers/docs/self-host#storage).',
      'Uploads take images up to 20 MB, video up to 500 MB and audio up to 50 MB.',
    ],
    image: {
      src: '/media/integrations/n8n.webp',
      alt: 'A finished n8n run: a form takes a photo and an idea, Looptake makes the clip and adds the captions',
      width: 1500,
      height: 950,
    },
  },
];
