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
      { href: 'https://github.com/looptake/n8n-nodes-looptake', label: 'Source on GitHub' },
    ],
    setup: [
      {
        title: 'Install the nodes',
        body: 'In n8n, open Settings, then Community nodes, then Install. Enter n8n-nodes-looptake. n8n 3 needs N8N_UNVERIFIED_PACKAGES_ENABLED=true until n8n has verified the package.',
      },
      {
        title: 'Create an API key',
        body: 'In Looptake, open Settings, then Developers. Give the key generations:read, generations:write and assets:write. The trigger also needs webhooks:write. Keys come with [your own server](/developers/docs/self-host) and with every [plan](/pricing) of Looptake Cloud, also Free.',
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
  {
    slug: 'comfyui',
    tool: 'ComfyUI',
    title: 'Looptake for ComfyUI: video, image and speech nodes',
    description:
      'ComfyUI nodes that make images, videos, speech and music with your own Looptake server or Looptake Cloud, and save local renders to your asset library.',
    heading: 'Looptake nodes for ComfyUI',
    lede: 'Four nodes put the models of your Looptake in a ComfyUI workflow, next to your local ones. One of them saves your own renders to Looptake, ready to use as a shot.',
    blurb: 'Nodes that make images, videos, speech and music, and save your local renders to Looptake.',
    links: [
      { href: 'https://registry.comfy.org/nodes/looptake', label: 'Looptake in the Comfy Registry' },
      { href: 'https://github.com/looptake/looptake-comfyui', label: 'Source on GitHub' },
    ],
    setup: [
      {
        title: 'Install the nodes',
        body: 'Search for Looptake in ComfyUI-Manager, or use the command below. You need ComfyUI 0.3.60 or later.',
      },
      {
        title: 'Create an API key',
        body: 'In Looptake, open Settings, then Developers. Keys come with [your own server](/developers/docs/self-host) and with every [plan](/pricing) of Looptake Cloud, also Free.',
      },
      {
        title: 'Enter the key',
        body: 'In ComfyUI, open Settings, then Looptake, and paste the key. For your own server, make the file looptake-server.txt in the user folder of ComfyUI, with the address of your server as its only line. The key never goes into a workflow, so you can share your workflows.',
      },
    ],
    code: [{ title: 'Install from the command line', code: 'comfy node install looptake' }],
    tables: [
      {
        title: 'The nodes',
        lede: 'The model list shows what your server can run now. "auto (cheapest)" takes the cheapest model that fits the other inputs.',
        head: ['Node', 'What it does'],
        rows: [
          { name: 'Generate Image', text: 'One to ten images from a prompt, also from reference images. The output is an IMAGE' },
          { name: 'Generate Video', text: 'A clip from a prompt, also from a first and a last frame. The output is a VIDEO and its URL' },
          { name: 'Generate Speech or Music', text: 'A spoken text or a track. The output is AUDIO' },
          { name: 'Save to Looptake', text: 'Puts images or a video from any node in your asset library' },
        ],
      },
    ],
    example: {
      title: 'Example: from an image to a video',
      lede: 'The picture above is a real run of the template image-to-video, which comes with the nodes.',
      steps: [
        { title: 'Generate Image', body: 'Makes a red paper boat on a lake at sunrise.' },
        { title: 'Generate Video', body: 'Takes the image as its first frame, and the boat drifts to the right.' },
        { title: 'Save Video', body: 'The video node of ComfyUI saves the clip. Any other video node can take it too.' },
      ],
    },
    limits: [
      'When you stop a workflow, a generation that already started still ends in Looptake. You find it in your library.',
      'A cloud model must be able to reach [the storage of your server](/developers/docs/self-host#storage) to read frames and references.',
      'Looptake also works the other way around: it runs your ComfyUI workflow templates [as a provider](/developers/docs/providers).',
    ],
    image: {
      src: '/media/integrations/comfyui.webp',
      alt: 'A ComfyUI workflow: Generate Image makes a red paper boat at sunrise, and Generate Video makes a clip that starts on it',
      width: 1600,
      height: 1000,
    },
  },
  {
    slug: 'activepieces',
    tool: 'Activepieces',
    title: 'Looptake for Activepieces: AI video in your flows',
    description:
      'An Activepieces piece for Looptake, the open-source AI video studio. Make clips, images, speech and whole videos in a flow, and run one-click apps.',
    heading: 'AI video in your Activepieces flows',
    lede: 'The Looptake piece makes clips, images, speech and whole videos in a flow. Its trigger starts a flow when a file is ready or a post is out.',
    blurb: 'A piece with eight actions for clips, images, speech, apps and whole videos, and a trigger.',
    links: [
      { href: 'https://www.npmjs.com/package/@looptake/piece-looptake', label: '@looptake/piece-looptake on npm' },
      { href: 'https://github.com/looptake/looptake-integrations/tree/main/activepieces', label: 'Source on GitHub' },
    ],
    setup: [
      {
        title: 'Install the piece',
        body: 'As an admin, open Platform Admin, then Setup, then Pieces, then Install Piece. Choose NPM Registry and enter @looptake/piece-looptake with its newest version.',
      },
      {
        title: 'Create an API key',
        body: 'In Looptake, open Settings, then Developers. Give the key generations:read, generations:write and assets:write. The trigger also needs webhooks:write. Keys come with [your own server](/developers/docs/self-host) and with every [plan](/pricing) of Looptake Cloud, also Free.',
      },
      {
        title: 'Connect',
        body: 'Add a Looptake step to a flow and connect with the key. For your own server, set the API URL to its address and /api/v1.',
      },
    ],
    code: [
      { title: 'Package', code: '@looptake/piece-looptake' },
      { title: 'API URL of your own server', code: 'https://studio.example.com/api/v1' },
    ],
    tables: [
      {
        title: 'Actions',
        lede: 'The lists of models, voices, templates and apps come from your server.',
        head: ['Action', 'Result'],
        rows: [
          { name: 'Generate Image', text: 'One or more images from a prompt, also from reference images' },
          { name: 'Generate Video', text: 'A clip from a prompt, also from a first or a last frame' },
          { name: 'Generate Speech', text: 'An MP3 of your text' },
          { name: 'Make a Production', text: 'A whole video from one idea: script, cast, storyboard, shots, voice, music and edit' },
          { name: 'Run an App', text: 'The result of a one-click [app](/apps)' },
          { name: 'Upload a File', text: 'A file in your library, with its URL for the other steps' },
          { name: 'Get a Run or Production', text: 'The state and the files of what an earlier step started' },
          { name: 'Custom API Call', text: 'Any route of the [API](/developers/reference)' },
        ],
      },
    ],
    example: {
      title: 'Example: a vertical version of each new clip',
      lede: 'The picture above is a real run of this flow.',
      steps: [
        { title: 'A webhook starts the flow', body: 'It brings the ID of a clip that is ready in Looptake.' },
        { title: 'Get a Run or Production', body: 'It reads the clip and gives its URL to the next step.' },
        { title: 'Run an App', body: 'The app Vertical reframe makes the clip 9:16, for Shorts and Reels.' },
      ],
    },
    limits: [
      'Activepieces stops a flow after 10 minutes by default. Start a production with a wait of 0, add a Delay step, and read it with Get a Run or Production.',
      'The URLs of the files can expire. Save a file in the same flow when you need it later.',
      'The trigger needs a public https address of your Activepieces.',
    ],
    image: {
      src: '/media/integrations/activepieces.webp',
      alt: 'A finished Activepieces flow: a webhook, a Looptake step that reads a clip and a Looptake step that makes it vertical, each marked as succeeded',
      width: 1540,
      height: 1460,
    },
  },
  {
    slug: 'dify',
    tool: 'Dify',
    title: 'Looptake for Dify: AI video tools for agents',
    description:
      'A Dify plugin for Looptake, the open-source AI video studio. Your workflow or agent makes images, clips, speech and whole videos, and runs one-click apps.',
    heading: 'AI video tools for Dify',
    lede: 'Seven tools for your Dify workflows and agents. They make images, clips, speech and whole videos with your own Looptake server or Looptake Cloud.',
    blurb: 'A plugin with seven tools for workflows and agents: images, clips, speech, apps and whole videos.',
    links: [
      { href: 'https://github.com/looptake/looptake-integrations/releases', label: 'Download the plugin' },
      { href: 'https://github.com/looptake/looptake-integrations/tree/main/dify', label: 'Source on GitHub' },
    ],
    setup: [
      {
        title: 'Install the plugin',
        body: 'Download the .difypkg file. In Dify, open Plugins, then Install plugin, then Local Package File, and choose it. You need Dify 1.21.1 or later.',
      },
      {
        title: 'Create an API key',
        body: 'In Looptake, open Settings, then Developers. Give the key generations:read and generations:write. Keys come with [your own server](/developers/docs/self-host) and with every [plan](/pricing) of Looptake Cloud, also Free.',
      },
      {
        title: 'Authorize',
        body: 'In Dify, open Looptake under the tools, select Authorize and paste the key. For your own server, set the API URL to its address and /api/v1.',
      },
    ],
    code: [{ title: 'API URL of your own server', code: 'https://studio.example.com/api/v1' }],
    tables: [
      {
        title: 'The tools',
        lede: 'Each tool gives a copy of the finished files in Dify, up to 30 MB a file, and their URLs in Looptake.',
        head: ['Tool', 'Result'],
        rows: [
          { name: 'Generate an image', text: 'One or more images from a prompt, also from reference images' },
          { name: 'Generate a video', text: 'A clip from a prompt, also from a first frame' },
          { name: 'Generate speech', text: 'An MP3 of your text' },
          { name: 'Make a production', text: 'A whole video from one idea: script, cast, storyboard, shots, voice, music and edit' },
          { name: 'List apps, Run an app', text: 'The one-click [apps](/apps) that your server can run, and their results' },
          { name: 'Get a result', text: 'The state and the files of what another tool started' },
        ],
      },
    ],
    example: {
      title: 'Example: a clip from one line about a product',
      lede: 'The picture above shows a real run: the picture took 40 seconds and the clip 60.',
      steps: [
        { title: 'Generate an image', body: 'It takes the line as its prompt.' },
        { title: 'Generate a video', body: 'It takes the url of the image as its first frame.' },
        { title: 'Output', body: 'The files of the second tool are the result of the workflow.' },
      ],
    },
    limits: [
      'A self-hosted Dify that checks plugin signatures refuses a local package until the plugin is in the Dify Marketplace.',
      'Dify stops a tool after 10 minutes by default. Make a production gives its ID at once, and Get a result reads it later.',
      'Dify must reach your Looptake and its storage to copy the files.',
    ],
    image: {
      src: '/media/integrations/dify.webp',
      alt: 'The trace of a finished Dify workflow: product picture 39.7 seconds, clip from the picture 59.6 seconds, each marked as done',
      width: 800,
      height: 620,
    },
  },
  {
    slug: 'open-webui',
    tool: 'Open WebUI',
    title: 'Looptake for Open WebUI: AI video in your chat',
    description:
      'A tool for Open WebUI that lets your chat model make videos, images and speech with Looptake, the open-source AI video studio. Self-host both on your server.',
    heading: 'AI video in your Open WebUI chat',
    lede: 'Ask your model for a clip and watch it in the chat. The tool is one Python file, and it works with your own Looptake server or Looptake Cloud.',
    blurb: 'A tool that makes clips, images, speech and whole videos from the chat, and plays them there.',
    links: [
      { href: 'https://openwebui.com/posts/looptake_ai_video_images_and_speech_afd54452', label: 'Get the tool from Open WebUI' },
      { href: 'https://github.com/looptake/looptake-integrations/tree/main/open-webui', label: 'Source on GitHub' },
    ],
    setup: [
      {
        title: 'Add the tool',
        body: 'In Open WebUI, open Workspace, then Tools, then New Tool, and paste the file looptake.py. An admin can also import it by its URL.',
      },
      {
        title: 'Enter your key',
        body: 'Open the valves of the tool. Paste a Looptake API key with generations:read and generations:write, from Settings, then Developers. For [your own server](/developers/docs/self-host), set api_url to its address and /api/v1.',
      },
      {
        title: 'Turn it on in a chat',
        body: 'Choose Looptake under the plus sign, then ask: Make a 5 second clip of a corgi in a yellow raincoat.',
      },
    ],
    code: [
      {
        title: 'URL for the import',
        code: 'https://raw.githubusercontent.com/looptake/looptake-integrations/main/open-webui/looptake.py',
      },
    ],
    tables: [
      {
        title: 'What your model can do',
        lede: 'The model gets the URL of each result, so it can use an image as the first frame of the next clip.',
        head: ['Function', 'Result'],
        rows: [
          { name: 'generate_image', text: 'One to four images from a text, also with reference pictures' },
          { name: 'generate_video', text: 'A clip from a text, also from a first frame' },
          { name: 'generate_speech', text: 'A recording of a text, with a player in the chat' },
          { name: 'make_production', text: 'A whole video from one idea: script, cast, storyboard, shots, sound, edit and render' },
          { name: 'check_production', text: 'The state of a production, and its video when it is ready' },
        ],
      },
      {
        title: 'Settings',
        lede: 'An admin sets them once. Each user can enter their own Looptake key in the chat controls.',
        head: ['Valve', 'Use'],
        rows: [
          { name: 'image_model, video_model, speech_model', text: 'A model ID of your Looptake. Empty takes its default' },
          { name: 'draft', text: 'The lowest and cheapest quality, to try things' },
          { name: 'max_wait_minutes', text: 'How long the chat waits for one result' },
        ],
      },
    ],
    example: {
      title: 'Example: from an idea to a clip in one chat',
      lede: 'Each step is one message. The picture above is a real chat.',
      steps: [
        { title: 'Ask for a picture', body: 'Make a photo of a corgi in a yellow raincoat on a rainy pier, 9:16.' },
        { title: 'Turn it into a clip', body: 'Now make a 4 second clip that starts on that picture. The corgi shakes off the rain.' },
        { title: 'Add a voice', body: 'Speak this line in a warm voice: Fresh beans every morning.' },
      ],
    },
    limits: [
      'Jobs take the credits of your plan, as in the app. Your own server has no limits.',
      'The chat model must support function calling.',
      'The tool does not run in the Tool Sandbox of Open WebUI, which has no HTTP package.',
    ],
    image: {
      src: '/media/integrations/open-webui.webp',
      alt: 'A chat in Open WebUI: the user asks for a 4 second clip that starts on a picture, and the clip of a corgi in a yellow raincoat plays in the chat',
      width: 1910,
      height: 1290,
    },
  },
];
