---
title: "Restyle a video with AI: change the look or the subject and keep the shot"
description: "Restyle a video with AI: pick a color look, a full repaint or a subject swap, write a two-part edit prompt, check it against the source and post it in 9:16."
metaTitle: "Restyle a Video With AI and Keep the Shot"
published: 2026-10-23
updated: 2026-12-05
keywords: [restyle video ai, ai video edit, replace object in video ai, ai video swap, edit ai video]
related: [swap-a-product-in-a-video, face-swap-a-video, ai-video-looks]
image: https://cdn.looptake.com/media/blog/swap-or-restyle-an-ai-video/cover.webp
imageAlt: "A woman films a scene while a man holds a reflector, and a screen shows the same street as a painting."
draft: false
---

To restyle a video with AI, pick the job (a color look, a subject swap or a full repaint), prepare the clip, write a prompt for a video edit model, export 9:16 and add the platform's AI label where it is required. Video edit models such as [Aleph 2.0](/models/runway/aleph-2) change the clip you have and keep its motion.

You already shot the clip: a product on a counter, a street scene, a pet. You want a new look or a different subject without reshooting it.

With the steps that follow, you can run the edit in the Looptake Lab, check the result frame by frame against your source and post it in 9:16 with the right label.

## Key takeaways

- A color grade applies one fixed adjustment to every frame. A restyle redraws each frame from your prompt.
- A video edit model changes your clip and keeps its motion and camera. A video model that starts from one frame makes a new clip.
- Flicker, smearing and mushy detail usually start in the source clip, so trim and steady it before you rerun.
- Never restyle a real customer into a fake testimonial. [The FTC's final rule](https://www.ftc.gov/news-events/news/press-releases/2024/08/federal-trade-commission-announces-final-rule-banning-fake-reviews-testimonials) bans fake reviews and testimonials.

## What you need before you restyle a video with AI

Before you restyle a video with AI, you need a Looptake account, one source clip you have the right to use, and that clip prepared so the model has little to get wrong.

![A woman at a desk looks at a street scene on a monitor, with a camera and a mug beside her.](https://cdn.looptake.com/media/blog/swap-or-restyle-an-ai-video/inline-1.webp)

Only restyle footage you own or have permission to use. If a person is on camera, get their consent first.

1. Trim to the key moment. Open Trim and cut the clip to the few seconds that carry the shot. According to [Looptake's Lab documentation](/developers/docs/lab), Remix takes a source clip of up to 30 seconds, and a shorter clip costs less.
2. Use steady footage. A tripod or a braced elbow gives the model a stable frame to repaint.
3. Shoot in clean, even light. Daylight from a window works. Avoid harsh shadows and blown-out highlights.
4. Start from the best resolution you have. If the file is small, run Upscale first for sharper, larger video.
5. Run Reframe to 9:16 before you restyle. The model then works on the frame viewers will see.
6. Treat audio as a separate job. Keep the source sound as an MP3 with Sound, then add it, music or a voiceover after the restyle.

### Why fast action and small files go wrong

Fast action and small files go wrong because a video edit model has to keep every frame consistent with the frames next to it. If neighboring frames differ too much, the result wobbles, like a flip book with badly matched pages.

Fast action changes a lot between frames, so the model has more to reconcile and the edges smear.

A low-resolution clip gives the model less detail to work from. Textures like fur, fabric and text come out mushy.

## How to restyle a video with AI: step by step

You restyle a video with AI in six steps: pick the job, pick the model type, write the edit prompt, run it in the Lab, reframe to 9:16, then add captions and music and schedule the post.

1. Pick the job. Three jobs look alike but change different things.
 - A Colour look preset (Warm, Cool, Mono, Noir, Faded film, High contrast, Vivid or VHS) applies one adjustment to color and tone, the same on every frame. Shapes and textures stay as filmed. Choose it when the footage is right and only the mood is wrong.
 - A restyle repaints textures and style in every frame while motion and timing stay. Choose it when you want a different medium, such as cels or watercolor.
 - A swap replaces one subject and keeps the rest of the shot.

 You should be able to say your job in one sentence, such as "same shot, colder mood" or "same shot, a fox instead of a dog."

2. Pick the model type. A video edit model changes your clip. A video model that starts from one frame of it makes a new clip, with new motion.

 Looptake lists [Aleph 2.0](/models/runway/aleph-2) for "Restyle a clip, swap objects or people, keep the motion" and [FLUX Video Edit](/models/black-forest-labs/flux-video-edit) for "Add, remove or replace things in a clip". Use Aleph 2.0 for restyles and FLUX Video Edit to add, remove or replace things.

 Choose an edit model when the original movement matters. The result should show your own camera move and timing.

3. Write the edit prompt in two halves: what changes, then what stays. Name one subject or one style plainly, then list what you want kept, such as the background, the camera move and the light.

 Run one change per pass, because two edits compete for the same pixels. Adapt these templates:
 - Style: "Restyle the clip as hand-drawn anime cels with a painted sky. Keep the camera move and the people's positions."
 - Subject: "Replace the raccoon with a red panda wearing the same tiny brown apron, doing the same pour with its paws. Keep everything else identical: the cafe, the cup, the camera move and the light."
 - Removal: "Remove the man at the back. The wall continues behind him."

 Short fragments also work: "watercolor illustration, soft edges" for style, "replace the dog with a fox" for a subject, "same street at dusk" for a background.

 Swaps of a similar size and shape work best, such as an animal for an animal or a can for a bottle. A cat into a horse changes the shape, so make a new generation instead.

4. Run it and compare. In the Looptake Lab, open Edit a clip, pick Restyle or swap, upload the trimmed clip, choose the edit model, paste the prompt and start the run.

 Open the source and the result side by side and check the same timestamps, for example 0:00, 0:03 and the last second. You should see the same motion and timing with the change applied. If the style looks too strong on a product, shorten the style words and run again.

 Models refuse known characters and brands. A refused item fails with the reason and is refunded in full, according to the [Lab docs](/developers/docs/lab).

 Play the result with sound on. If the audio is missing or wrong, add your original track back with Sound or pick a new track in Music.

5. Reframe to 9:16. Open Reframe and choose 9:16 (1:1, 4:5 and 16:9 are also available). You should see the subject centered in a tall frame with nothing cut off. Check the first second closely, because that is the frame viewers see before they scroll.

6. Add captions and music, then schedule. Run Caption for word-timed captions and set the music level under any speech. Connect your TikTok, Instagram or YouTube account through ViceVox and pick a slot in Calendar. You should see the post listed on its date. If the result looks real, switch on the platform's AI-content label when you post.

A worked example: an 8 second clip of a raccoon in an apron stacking cups. Trim it to the 5 seconds where the cups go up, write "Replace the raccoon with a red panda in the same apron. Keep the counter and the light," and run it. The red panda should stack the cups at the same speed on the same counter.

To put a new character into a clip's moves, see [motion transfer for any dance or move](/blog/ai-motion-transfer). To make one variant per product from a product picture, see [how to swap the product in a video](/blog/swap-a-product-in-a-video). [Make your first video](/app/sign-up) to run the steps on your own clip.

## Common mistakes when you restyle a video and how to avoid them

Restyle mistakes come from the source clip, the prompt strength or the permissions, and each technical one has a fix you can apply in one rerun.

A model that redraws each frame on its own gives each one slightly different texture and edges. Played in sequence, those differences read as flicker.

A model that treats the clip as a sequence can carry a texture from one frame to the next. A steadier source gives it less to correct.

| Symptom | Likely cause | Fix |
|---|---|---|
| Flicker | Frames are redrawn with small differences, or the source shakes | Use a shorter, steadier clip, lighten the style and run it again |
| Smearing on motion | Fast action or a camera whip changes too much between frames | Trim to the slowest moment and use one shot per run |
| Mushy detail | The source has low resolution | Run Upscale before you restyle |
| Distorted faces | A small or turning face, or a heavy style | Frame the face larger, lighten the style and write "keep the face unchanged" in the prompt |
| Style too strong for a product | The prompt asks for a full repaint | Restyle the background only and name the product's shape, label and color in the prompt |
| Style shifts between cuts | Each cut is read on its own | Restyle one shot per run with the same prompt, then join the clips |

For clips with cuts, the [multi-shot AI video guide](/blog/multi-shot-ai-video) explains why one run per shot keeps a scene consistent.

Small text such as labels and signs can come out wrong after an edit. Pause on every frame that shows text and check the spelling before you post.

No setting fixes the permission mistakes:

1. Restyling a real person on camera without their consent. Ask before you edit and keep the permission in writing. A new look still shows the same person.
2. Using footage you don't have the rights to. Restyle only clips you shot, own or have a license to change.
3. Turning a real customer into a fake testimonial. Never restyle a customer's clip to say or show something they didn't. In Looptake, AI presenters are generated people and are never shown as real customers.
4. Skipping the platform label. When a restyle changes how real people or places look, turn on the AI-content label in the TikTok, Instagram or YouTube upload screen.

## How to check that your restyled video worked

You check a restyled video by playing it beside the source and running five checks before you post.

![A man at a wooden table holds a small bottle, with vases and plants on shelves behind him.](https://cdn.looptake.com/media/blog/swap-or-restyle-an-ai-video/inline-2.webp)

1. Compare the shot. Open the source and the restyle side by side and pause both at the first frame, the middle and the last second. You should see the same pose, camera position and cut points at each timestamp, and both clips should run the same length. If the restyle drifts, trim the source tighter and rerun.
2. Inspect the details. Zoom in on faces, hands, product shape, logo and any text on packaging. You should see five fingers, a face that stays the same person, and logo letters you can read. A bent product or a warped logo means the style is too strong, so rerun with a lighter prompt.
3. Check the frame. Play the clip on your phone. It should fill a 9:16 screen with no black bars, and every caption should sit clear of the platform's buttons and text overlay.
4. Listen to the audio. You should hear what you intended: the original track kept, muted or replaced, with no leftover sound from the source under a new track.
5. Confirm the rules. Make sure you own the footage or have permission to use it, and that anyone on camera agreed to a restyled version.

Then apply each platform's label. Read [TikTok's newsroom page on AI-generated content labels](https://newsroom.tiktok.com/en-us/new-labels-for-disclosing-ai-generated-content), [YouTube's help page on disclosing altered or synthetic content](https://support.google.com/youtube/answer/14328491) and [Meta's page on labeling AI content](https://about.fb.com/news/2024/04/metas-approach-to-labeling-ai-generated-content-and-manipulated-media/). Check how each one treats edits to real footage, then set the label in that app's upload screen as the page describes. If a page doesn't clearly cover your edit, apply the label.

## Frequently asked questions

### What is the difference between an AI restyle and a filter?

A filter or color grade applies the same fixed adjustment to every frame (color, contrast, grain) and leaves the content as filmed. A restyle uses a video edit model that repaints the clip from your prompt, so textures, objects and subjects can change while motion, camera and timing stay. Pick a grade for mood and a restyle for a new look.

### Can I restyle a video and keep the same faces?

You can keep the same faces by naming what stays in the prompt, such as "keep the same woman, change only the room", then checking the first frame. To change only a face, use Face swap, which needs your consent statement. [How to face swap a video](/blog/face-swap-a-video) covers it. Anyone on camera must consent before you restyle them.

### How long can the clip be?

Remix takes a source clip of up to 30 seconds. Edit models are priced per second of the source clip, as each model page shows. Cut the clip to the key moment with Trim first: a shorter clip costs less and gives the model fewer frames to keep consistent.

### Do I have to label a restyled video as AI?

Label it whenever the platform asks, especially when restyled footage of a person or place looks real. Read the AI-content rules in the TikTok, Meta and YouTube help centers before you post, since the wording changes. Never present a restyled person as a real customer testimonial.

### How much does a restyle cost and what happens if it fails?

[Looptake's pricing page](/pricing) says that a failed job costs nothing.
A failed job costs nothing, according to the [Looptake FAQ](/faq).

## Restyle your first clip today

Start with one clip and take it from source to scheduled post this week.

- Today: trim one clip to its key moment and pick one job: a Colour look, a subject swap in Remix, or a full repaint with a video edit model.
- This week: run a light and a strong version of the same clip and play both beside the source. Keep the one where the shot and the product still match, then reframe it to 9:16 and add captions and music.
- Next post: schedule the clip in Publish with the AI label the platform asks for. Check Analytics once it's live.

Put your strongest moment in the opening seconds. The [viral content principles](/viral-content-principles) cover what to show first.

Restyle a video with AI on one clip you own, and compare it to the source before anything posts. [Make your first video](/app/sign-up).

## Sources

[FTC: final rule banning fake reviews and testimonials](https://www.ftc.gov/news-events/news/press-releases/2024/08/federal-trade-commission-announces-final-rule-banning-fake-reviews-testimonials)
