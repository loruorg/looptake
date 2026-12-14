---
title: "AI video aspect ratios: which models make 9:16, 1:1 and 21:9"
description: "Which AI video models make 9:16, 1:1 and 21:9, what a crop from 16:9 to 9:16 throws away, and how to fix a finished clip with Reframe or a new 9:16 render."
metaTitle: "AI Video Aspect Ratios: 9:16, 1:1, 16:9 and 21:9"
published: 2026-08-19
updated: 2026-10-31
keywords: [ai video aspect ratio, vertical ai video, 9:16 ai video generator, square ai video, widescreen ai video]
related: [4k-ai-video, which-ai-video-model-for-which-shot, image-to-video-prompts]
image: https://cdn.looptake.com/media/blog/ai-video-aspect-ratios/cover.webp
imageAlt: "A woman arranges a tall, a square and a wide black panel on a table in a bright studio."
draft: false
---

Pick your AI video aspect ratio before you generate, because each model accepts only the ratios on its own list. For TikTok, Instagram Reels and YouTube Shorts, generate in 9:16 at 1080x1920: the clip fills the vertical frame, so it needs no crop, bars or expansion. For a 21:9 shot, choose a model that lists 21:9.

A 16:9 clip uploaded to a vertical feed shrinks to a strip with bars above and below. Cropping it to fill the screen can push the subject out of view, and expanding the edges with AI or regenerating the clip are the other options.

After reading, you can choose a ratio for each platform, know which models make 9:16, 1:1 and 21:9, and fix a finished clip when you have to.

## Key takeaways

- A 1920x1080 frame cropped to 9:16 keeps about 608 pixels of width (1080 x 9/16), roughly 32% of the original.
- Every video model in the [Looptake catalog](/models) makes 9:16 except Hailuo 2.3, which is 16:9 only.
- Fewer models make 21:9. [Veo 3.1's page](/models/google/veo-3.1) lists only 16:9 and 9:16.
- Before you join clips, give them one ratio: run any 16:9 clip through Reframe at 9:16 first.

## What is AI video aspect ratio?

An AI video aspect ratio is the shape of the frame, written as width to height, such as 9:16 or 16:9, and video models take it as a setting next to the prompt. [Wikipedia's aspect ratio article](https://en.wikipedia.org/wiki/Aspect_ratio_(image)) defines it as "the ratio of an image's width to its height."

![A woman looks at three blank boards in tall, square and wide shapes in a bright studio.](https://cdn.looptake.com/media/blog/ai-video-aspect-ratios/inline-1.webp)

9:16 means 9 units wide for every 16 tall, a full-screen vertical frame such as 1080x1920 pixels. For that frame, 1080 / 1920 = 0.5625, which equals 9/16. 16:9 is the standard widescreen frame, and 1:1 is a square.

Resolution is how many pixels (the small colored dots that make up a frame) the video holds. The ratio is the shape and the resolution is the pixel count, so you set them separately. For the resolution question, see our guide to [4K AI video](/blog/4k-ai-video).

When a frame's shape doesn't match the screen, the player does one of two things. It adds letterbox bars, which are empty strips above and below or beside the picture. Or it crops the video, cutting the edges away to fill the screen.

YouTube's help center says [the standard aspect ratio on computers](https://support.google.com/youtube/answer/6375112) is 16:9. Pixel sizes for each shape follow from a 1080-pixel side: 1080 x 16/9 = 1920, and 1080 x 21/9 = 2520.

| Ratio | Shape | Common use | Common pixel size |
|---|---|---|---|
| 9:16 | Tall vertical | Full-screen vertical video (TikTok, Reels, Shorts) | 1080x1920 or 720x1280 |
| 1:1 | Square | Feed posts | 1080x1080 |
| 4:5 | Slightly tall | Feed posts | 1080x1350 |
| 16:9 | Wide | YouTube and TV | 1920x1080 |
| 21:9 | Very wide | Cinema-style widescreen | About 2520x1080 |

A 1080x1920 frame holds 1080 x 1920 = 2,073,600 pixels. A 720x1280 frame holds 720 x 1280 = 921,600. Both are 9:16, but the first has 2.25 times as many pixels (2,073,600 / 921,600).

On a phone, a vertical clip fills the whole screen, so a 720x1280 file spreads fewer pixels across the same space. Fine detail and small caption text have less to work with. Pick 1080x1920 when the model offers it.

## How to choose an AI video aspect ratio before you generate

You choose an AI video aspect ratio as a setting next to the prompt, before you generate, so the clip arrives in the shape you need and nothing is cropped or expanded afterward. Words like "vertical" in the prompt are not a ratio setting.

In the Looptake Lab, the setting sits on the Video tool, and each model offers only the ratios on its own list.

1. Pick one destination per clip: TikTok, Reels, Shorts or a feed.
2. Look up that destination's ratio. Vertical full-screen placements use 9:16.
3. Open the model's page in the [Looptake models catalog](/models) and confirm it makes that ratio. If the list lacks it, switch models now, not after rendering.
4. Set the ratio in the Video tool, then write the prompt. Describe the scene only.
5. Play the result on your phone. The clip should fill the screen with no bars, and the subject should sit clear of the caption area.

A short made with the [Looptake AI video generator](/ai-video-generator) is rendered in 9:16 from one sentence, so it needs no ratio step.

### If the footage already exists

When the clip or photo is already made, the source decides the fix:

- Vertical source: keep it as is.
- Wide source with the subject near the center: use Reframe, which [cuts a clip to 9:16, 1:1, 4:5 or 16:9](/changelog), and pick 9:16.
- Wide source with the subject near an edge: regenerate the clip in 9:16, because a center crop would cut the subject.
- A still photo: use Expand to extend it to a new frame. Expand works on photos, not on video.

To animate an expanded 9:16 still, load it into the Video tool as a first frame. Our guide to [image-to-video prompts](/blog/image-to-video-prompts) covers how to write that prompt.

To skip the repair step, [make your first video](/app/sign-up) in 9:16 from the start, and keep Reframe for clips you already have.

## AI video aspect ratio best practices for vertical shorts

Vertical shorts stay readable when you keep the subject and text out of the parts of the 9:16 frame that the app covers, and match caption length to how fast a viewer can read.

On TikTok, Instagram Reels and YouTube Shorts, the username, caption, action buttons and progress bar sit on top of your picture. Their size and position differ by app and change with updates.

To map them, upload your video as a private draft, open it on your phone the way a viewer would, and note what each interface element hides. Do this once per platform and keep the notes.

1. Use one ratio per video when you join clips. A single 16:9 clip among vertical ones gets bars or a crop. Run it through Reframe at 9:16 first, then combine everything with Join clips.
2. Put the face or product in the middle of the frame, with room on all four sides. The areas the interface covers in your private draft are off limits for anything the viewer must see.
3. Move text out of the bottom of the frame, where the caption, username and buttons gather. Compare your draft and place burned-in captions and on-screen text in a spot that stays clear.
4. Check the first frame in the feed, since it is what a viewer sees while scrolling. Confirm the subject is visible and that no interface element sits on the first words.
5. Tie caption length to speaking pace. As a rule of thumb, take about 150 words per minute: 150 x 15 / 60 = 37.5, so a 15 second clip fits about 37 words and a 30 second clip about 75. Paste your script into the [caption length checker](/caption-length-checker) to see where it lands.
6. Export one spec. Use 1080x1920 at 9:16 with burned-in captions, and post the same file to all three platforms. Re-export only when a private draft shows something covered.

To test these habits, Looptake's [free tools page](/resources) lists a caption length checker and a free AI UGC render. A short render shows where captions land against the interface before you commit to a longer video.

## Which AI video models make 9:16, 1:1 and 21:9

Each model makes only the ratios on its list. The table groups the video models in the [Looptake models catalog](/models) by those lists.

| Ratios listed | Models | Fits |
| --- | --- | --- |
| 16:9, 9:16 | Veo 3.1, Veo 3.1 Fast, Veo 3.1 Lite, Wan 2.6, Gen-4.5 | Vertical or widescreen |
| 16:9, 9:16, 1:1 | Kling 3.0 Standard, Kling 3.0 Pro, Kling O1 | Square feed posts |
| 16:9, 4:3, 1:1, 3:4, 9:16 | Wan 3.0, Wan 3.0 Prime, Wan 2.7 | Portrait and classic shapes |
| Those five plus 21:9 | Seedance 2.5, FLUX 3 Video, Hailuo 3, Hailuo 3 Max, HeyGen Video | Cinematic widescreen |
| Those plus 21:9 and 9:21 | Seedance 2.0, Seedance 2.0 Fast, Seedance 2.0 Mini, Seedance 1.5 Pro, HappyHorse 1.0 and 1.1 | Ultra-wide and ultra-tall |
| 16:9, 9:16, 1:1, 4:3, 3:4, 3:2, 2:3 | Grok Imagine Video, 1.5 and 1.5 Lite | Photo-style 3:2 and 2:3 |

9:21 is a very tall frame, taller than a phone screen. Hailuo 2.3 is the one catalog model with no 9:16: it makes 16:9 only. To match a model to a shot type, see [which AI video model fits which shot](/blog/which-ai-video-model-for-which-shot).

Generating at the right ratio is one of four routes to the shape you need, and the only one that needs no fix afterward.

| | Generate natively | Crop or Reframe | Bars or blur | Expand a still, then animate |
| --- | --- | --- | --- | --- |
| What you keep | Full frame composed for the shape | Center of the original | The whole picture | The photo plus generated edges |
| What you lose | Nothing | The edges | Picture size (it shrinks) | Edge accuracy (artifacts) |
| Resolution | Full, at the ratio you chose | Full, for what remains | Lower, the picture sits smaller | Set by the animation model |
| Fits when | The clip is new | The subject sits near the center | Every edge matters | You start from a photo |

## Advanced AI video aspect ratio tips: expanded frames, limits and AI labels

Advanced ratio work means knowing what each repair costs (a crop loses pixels, an expansion invents edges, a join exposes mismatched frames) and reading each platform's AI label rule before posting generated footage.

![A man lays out empty frames of different shapes on a work table in a sunlit studio.](https://cdn.looptake.com/media/blog/ai-video-aspect-ratios/inline-2.webp)

### What a crop throws away

A crop discards pixels you can't get back. A 9:16 crop of a 1920x1080 frame keeps the full 1080-pixel height and only a narrow vertical strip of the width.

If a person stands in the left quarter of a 16:9 clip, they sit between pixel 0 and pixel 480. A strip centered on pixel 960 runs from about 656 to 1264, so that person is cut out entirely. Slide the strip left and you lose whatever stood on the right.

Cropping the same 1920x1080 frame to 21:9 keeps a 1920 x 822.9 strip (1920 x 9/21 = 822.9). For a 21:9 shot, pick a model that lists 21:9 rather than cropping a 16:9 clip.

### Check expanded edges at full size

Expanding a still means the model invents the new edges. Generated edges can show repeated patterns, soft detail or light that doesn't match the original.

Zoom to full size and check every new edge before you animate the still, because the animation carries any flaw into every frame. If an edge looks wrong, expand again with a different prompt or crop in tighter.

Expanding a photo works best when the new area is plain, such as sky, wall or floor.

### Compose for the ratio in the prompt

Write the framing into the prompt so the model builds the shot for the frame you chose.

- In 9:16, place the subject in the center third and leave room above the head for the caption and interface.
- In 21:9, stage the action across the width, with the subject on one side and the activity on the other.

Keep one ratio in every shot of a multi-shot scene, so no clip needs repair at the joins. Our guide to [multi-shot AI video](/blog/multi-shot-ai-video) covers how to plan those scenes.

### Check the AI label rule before you post

Generated or expanded footage can fall under a platform's AI-content labeling rules. TikTok's newsroom has a post on [new labels for disclosing AI-generated content](https://newsroom.tiktok.com/en-us/new-labels-for-disclosing-ai-generated-content). Meta has a post on [its approach to labeling AI-generated content](https://about.fb.com/news/2024/04/metas-approach-to-labeling-ai-generated-content-and-manipulated-media/) and manipulated media.

[YouTube's help page on disclosure](https://support.google.com/youtube/answer/14328491) covers disclosing use of altered or synthetic content. Read the current page for each platform before you schedule a post, since the wording can change.

A generated person must never appear as a real customer or testimonial. Once the ratio and the label are settled, the [viral content principles](/viral-content-principles) cover what keeps viewers watching.

## Frequently asked questions

### What aspect ratio should AI video be for TikTok, Reels and Shorts?

Generate in 9:16 for TikTok, Instagram Reels and YouTube Shorts, the full-screen vertical formats. Use 16:9 for standard YouTube uploads. Before you post 4:5 or 1:1 to Instagram, check Instagram's help page for the current feed and profile grid ratios.

### Which AI video models make 9:16, 1:1 or 21:9?

Every video model in the catalog except Hailuo 2.3 makes 9:16. Kling 3.0, Wan 3.0, Seedance and Grok Imagine Video also make 1:1. 21:9 is on the lists of Seedance, FLUX 3 Video, Hailuo 3, HeyGen Video and HappyHorse, and not on Veo 3.1 or Kling. The table above has the full lists.

### Can you change a 16:9 video to 9:16 without losing content?

Only one of three routes keeps everything, and it changes the shot. Reframing cuts off the left and right edges. Bars keep the whole frame but shrink the picture. Regenerating the clip in 9:16 recomposes the shot for the tall frame, so nothing is cut.

### Does a higher resolution change the aspect ratio?

Resolution sets how many pixels the frame has, and the ratio stays the same. A 720x1280 file and a 2160x3840 file are both 9:16, because 720 divided by 1280 and 2160 divided by 3840 each equal 9/16. A higher setting makes the same shape sharper.

### Do generated videos need an AI label?

TikTok, Meta (Instagram) and YouTube each set their own rules for labeling AI-generated or edited content, and they differ by platform. Read each help page before you post realistic generated footage or an expanded frame. Never present a generated person as a real customer.

## Next steps: pick the ratio before you generate

Start with the next clip you plan. Write its destination and ratio next to the idea: TikTok, Instagram Reels or YouTube Shorts means 9:16, and a standard YouTube upload means 16:9.

This week, run one clip through the full check:

1. Generate one clip in 9:16 on a model that lists that ratio in its settings.
2. Upload it as a private draft.
3. Check where the username, caption and buttons cover the frame, and note what part of your subject sits underneath.

Within the month, work on existing footage:

1. Reframe one existing clip with the Reframe tool, then check all four edges for cut-off subjects or generated artifacts.
2. Add the platform's AI label where its policy requires it for generated or expanded footage.

Make a first video with Looptake and set 9:16 before the first frame is rendered. Under [Looptake pricing](/pricing), you see the price before you run. [Make your first video](/app/sign-up).

## Sources

[Aspect ratio (image) - Wikipedia](https://en.wikipedia.org/wiki/Aspect_ratio_(image)) · [Change the aspect ratio of your video - YouTube Help](https://support.google.com/youtube/answer/6375112) · [TikTok: new labels for disclosing AI-generated content](https://newsroom.tiktok.com/en-us/new-labels-for-disclosing-ai-generated-content) · [Meta: labeling AI-generated content and manipulated media](https://about.fb.com/news/2024/04/metas-approach-to-labeling-ai-generated-content-and-manipulated-media/) · [YouTube Help: disclosing altered or synthetic content](https://support.google.com/youtube/answer/14328491)
