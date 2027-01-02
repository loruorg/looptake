/**
 * The open-source guide, /best/open-source-ai-video-generators. Every fact about another project is
 * from its own README and LICENSE file, on the day in `CHECKED`.
 */
import type { Roundup } from './types';

const CHECKED = '2026-12-30';
const repo = (path: string) => `https://github.com/${path}`;

export const OPEN_SOURCE_ROUNDUP: Roundup = {
  slug: 'open-source-ai-video-generators',
  title: 'The best open-source AI video generators',
  metaTitle: 'Best Open-Source AI Video Generators to Self-Host',
  metaDescription:
    'Nine open-source AI video generators you can self-host, compared on license, hardware, script-to-cut workflow and API, with the limit of each one.',
  lede: 'Nine projects with an open-source license that make AI video on your own computer or server. Some run open models on your GPU. Others send each job to a provider with your own key.',
  category: 'open-source AI video generators',
  criteria: [
    'How much of the video it makes: single clips, or a script, a cast, shots and a cut',
    'What it needs to run: a GPU, or any small server with your own provider keys',
    'What the license lets you do with the code, at work too',
    'Whether a script or an AI agent can run it: API, CLI or MCP',
  ],
  items: [
    {
      name: 'Looptake',
      bestFor:
        'Videos with more than one shot. A [production](/productions) goes from one idea to script, cast, storyboard, shots, sound and cut, with the same characters in every shot and every episode.',
      limitation:
        'A web app that you run with Docker, so there is no desktop installer. Cloud models also need an S3 bucket that the internet can reach.',
      url: repo('looptake/looptake'),
    },
    {
      name: 'ComfyUI',
      bestFor:
        'Full control of one image or clip. A node graph runs open models on your own GPU, and a library of saved workflows is ready to load.',
      limitation: 'You build each result as a graph. It does not plan a script, a cast or the cut of a longer video.',
      url: repo('Comfy-Org/ComfyUI'),
    },
    {
      name: 'OpenTV',
      bestFor: 'Short dramas and motion comics, from more than 200 templates on an infinite canvas with a timeline editor.',
      limitation: 'Built around short dramas and a coding agent. Local generation without a paid model is on its roadmap.',
      url: repo('nexu-io/opentv'),
    },
    {
      name: 'Open Higgsfield',
      bestFor: 'Single clips and presets for ads, shorts and faceless videos, in a desktop app for macOS, Windows and Linux.',
      limitation: 'Only one of its three API providers covers every feature. The others run pictures and video.',
      url: repo('synvia-corp/Open-Higgsfield'),
    },
    {
      name: 'Open Generative AI',
      bestFor: 'A desktop app with separate studios for image, video, lip-sync and cinema shots.',
      limitation: 'Cloud models run through one paid API. Local models work in the desktop app only.',
      url: repo('Anil-matcha/Open-Generative-AI'),
    },
    {
      name: 'Freefield',
      bestFor: 'One-click image, video and effects apps that use open models only, each with its measured time and video memory.',
      limitation: 'Most apps need an NVIDIA card with 24 GB, your own or rented by the hour.',
      url: repo('neuregex/freefield'),
    },
    {
      name: 'LTX Desktop',
      bestFor: 'Clips on your own machine from text, a picture or a sound file, plus retakes of one part of a clip.',
      limitation: 'It runs one family of models. The project recommends 24 GB of video memory, or a Mac with 48 GB, and calls the app a beta.',
      url: repo('Lightricks/LTX-Desktop'),
    },
    {
      name: 'MoneyPrinterTurbo',
      bestFor: 'Narrated topic videos: it writes the script, finds stock footage, and adds a voice, subtitles and music. No GPU needed.',
      limitation: 'It matches footage to a narration. There is no storyboard and no recurring cast.',
      url: repo('harry0703/MoneyPrinterTurbo'),
    },
    {
      name: 'OpenShorts',
      bestFor: 'Cutting a podcast or a webinar into captioned vertical clips, with face tracking and dubbing.',
      limitation: 'Most of it starts from a long video that you already have.',
      url: repo('mutonby/openshorts'),
    },
  ],
  table: {
    caption: 'License, hardware and interfaces of each project',
    columns: ['License', 'Runs on', 'Script to final cut', 'For code and agents'],
    rows: [
      { name: 'Looptake', cells: ['AGPL-3.0. SDK, CLI and MCP server: MIT', 'Docker, 2 CPU cores and 4 GB of RAM. GPU optional', 'Yes', 'REST API, CLI, MCP, TypeScript SDK'] },
      { name: 'ComfyUI', cells: ['GPL-3.0', 'Windows, macOS, Linux. GPU', 'No', 'Local API, CLI, MCP'] },
      { name: 'OpenTV', cells: ['Apache-2.0', 'Desktop app or Node.js, with FFmpeg', 'Yes, for short dramas', 'MCP'] },
      { name: 'Open Higgsfield', cells: ['MIT', 'Desktop app or Docker. GPU optional', 'In its shorts and faceless studios', 'HTTP API, CLI, MCP'] },
      { name: 'Open Generative AI', cells: ['MIT', 'Desktop app or Docker. GPU optional', 'No', 'CLI and MCP in the hosted version'] },
      { name: 'Freefield', cells: ['MIT', 'Docker with an NVIDIA GPU, 24 GB for most apps', 'No', 'ComfyUI workflows'] },
      { name: 'LTX Desktop', cells: ['Apache-2.0', 'NVIDIA GPU with 24 GB, or a Mac with 48 GB, recommended', 'No', 'None listed'] },
      { name: 'MoneyPrinterTurbo', cells: ['MIT', 'Desktop app, Docker or Python 3.11. GPU optional', 'Yes, from stock footage', 'API, CLI'] },
      { name: 'OpenShorts', cells: ['MIT', 'Docker, 8 GB of RAM or more', 'From a long video', 'REST API, MCP'] },
    ],
    note: `Read in each project’s README and LICENSE file on ${CHECKED}.`,
  },
  sections: [
    {
      title: 'Check the license before you build on it',
      body: [
        'MIT and Apache-2.0 let you use, change and sell the code if you keep the notices. GPL-3.0 asks you to share your changes when you give the program to others. AGPL-3.0, the license of Looptake, asks the same when people use your changed version over a network.',
        'Public code is not always open source. Huobao Drama, a popular short-drama generator, has a license that forbids commercial use (CC BY-NC-SA 4.0). WanGP, a local app for cards with little memory, has its own license: you may sell the videos you make, but not the app or paid access to it.',
        'The license of the app does not cover the model. Each open model has its own terms for commercial use, so read those too.',
      ],
    },
    {
      title: 'Do you need a GPU?',
      body: [
        'Only to run the video model yourself. With provider keys, the provider’s computers do that work, and a server with 2 CPU cores can run the studio. You pay the provider for each job. [What AI video costs](/ai-video-cost) has the price per second.',
        'With a GPU there is no price per job, only the card and the power. A common setup is ComfyUI for the models and a studio on top. Looptake does this with your ComfyUI server and workflow templates for images, upscaling and video. It also works the other way, with [Looptake nodes in ComfyUI](/integrations/comfyui). See [providers](/providers) and the [self-host guide](/developers/docs/self-host).',
      ],
    },
  ],
  faq: [
    {
      q: 'What is the best open-source AI video generator?',
      a: 'For a video with a script, a cast and several shots, Looptake. For one clip on your own GPU, ComfyUI. For narrated videos from stock footage, MoneyPrinterTurbo. For clips from a podcast, OpenShorts.',
    },
    {
      q: 'Is there an open-source alternative to Higgsfield?',
      a: 'Yes. Looptake, OpenTV, Open Higgsfield and Freefield each describe themselves that way. Looptake has every Higgsfield feature and also makes whole productions. See [the Higgsfield alternative](/higgsfield-alternative).',
    },
    {
      q: 'Can I run an AI video generator offline?',
      a: 'Yes, when the models are on your own hardware. ComfyUI and LTX Desktop work that way. In Looptake, a local language model, a local voice server and ComfyUI make a whole video with no paid key.',
    },
    {
      q: 'Is an open-source AI video generator free?',
      a: 'The software is. Each job then costs what the provider charges, or nothing on your own GPU.',
    },
    {
      q: 'Can I sell videos made with open-source tools?',
      a: 'The license of the tool rarely limits the videos. The terms of the model can. Check both for each model you use.',
    },
  ],
  related: ['ai-video-generators', 'faceless-video-generators', 'ai-clipping-tools'],
};
