---
title: "How to make a longer AI video"
description: "How to make a longer AI video: plan the length from the script, then use a 30 second model, chain clips frame to frame or join a sequence of shots under one voice."
metaTitle: "How to Make a Longer AI Video: 30 to 60 Seconds"
published: 2026-10-20
updated: 2026-10-31
keywords: [longer ai video, how long can ai video be, extend ai video, ai video 30 seconds, chain ai video clips]
related: [multi-shot-ai-video, image-to-video-prompts, ai-video-cost-per-second]
image: https://cdn.looptake.com/media/blog/make-a-longer-ai-video/cover.webp
imageAlt: "A woman works on a laptop at a window desk next to a camera on a tripod."
draft: false
---

To make a longer AI video, write the script first, then build the video from 5 to 10 second shots generated in the Video tool. Continue from a last frame only when one shot must run longer, and check every join. Trim the ends, combine the clips in Join clips, and put one voiceover and one music track under the whole video.

You have a 5 to 10 second clip in 9:16 and a 30 second script. The video needs more footage than one generation gives you, and the extra seconds have to look and sound like the same video.

After these steps you can pick a length that fits the script, build it from shots or extensions, catch jumps at each join, and keep one voice, one music bed and one set of captions across every clip.

## Key takeaways

- Chained extensions add up drift in face and motion. A cut between shots resets it.
- For anything over 30 seconds, a sequence of 2 to 6 second shots is easier to fix than one long take.
- Mute each clip's generated audio before joining, so the sound stays the same at every cut.
- Run Caption last, on the joined file, and again after any trim.

## What you need before you start

Before you start a longer AI video, settle five things: the script, the target duration, your model's longest run, a Looptake plan and a rough idea of cost.

![A woman writes a plan in a notebook with sticky notes at a desk with an old computer and tapes.](https://cdn.looptake.com/media/blog/make-a-longer-ai-video/inline-1.webp)

Write the script first, because the voiceover sets the length. Speech runs at about [150 words per minute](https://en.wikipedia.org/wiki/Words_per_minute) as a rule of thumb, so a 30 second video holds 150 x 0.5 = about 75 words. A 60 second video is about 150 words.

Turn the word count into shots. Divide 30 seconds by 5 second shots and you get six shots of about 12 words each (75 / 6 = 12.5). With 10 second shots you need three, at about 25 words each.

Choose the length the script needs. A single offer or tip fits in 30 seconds. A short explainer with three points needs about 60 seconds and 150 words.

Then find what one run of your model produces. The [Looptake model pages](/models) list the longest run for each video model: 30 s for Wan 3.0, Wan 3.0 Prime and Seedance 2.5.

| Longest run | Models |
|---|---|
| 30 s | Wan 3.0, Wan 3.0 Prime, Seedance 2.5 |
| 20 s | FLUX 3 Video |
| 15 s | Seedance 2.0, 2.0 Fast and 2.0 Mini; Kling 3.0 Standard and Pro; Hailuo 3 and 3 Max; Grok Imagine Video, 1.5 and 1.5 Lite; HappyHorse 1.0 and 1.1; HeyGen Video |
| 12 s | Seedance 1.5 Pro |
| 10 s | Wan 2.6, Wan 2.7, Kling O1, Hailuo 2.3, Gen-4.5 |
| 8 s | Veo 3.1, Veo 3.1 Fast, Veo 3.1 Lite |

Divide your target by the model's limit to count shots. On an 8 second model, a 30 second video needs at least four shots (30 / 8 = 3.75). On a 15 second model it needs two.

Pick a plan last. According to [Looptake's pricing page](/pricing), 

Cost grows with length. On the same model and tier, a 60 second video costs about twice a 30 second one. Per-second numbers are in the breakdown of [AI video cost per second](/blog/ai-video-cost-per-second).

## How to make a longer AI video: step by step

A longer AI video comes from one of three routes, followed by the same assembly: trim, join, then one voice and one music track.

| Route | What the viewer sees | Drift risk | Cost | Best for |
|---|---|---|---|---|
| One long take | One continuous shot | Grows with every second | A retry pays for the full length again | One moment that must not cut |
| Chained clips | Continuous action, no cut at the joins | Adds up over four or five links | One generation per link | One action that runs on |
| Sequence of shots | Visible cuts, 2 to 6 seconds each | Resets at every cut | Short generations, retry one shot at a time | Anything over 30 seconds |

For a long take, set the duration in the Video tool on a model such as Wan 3.0 or Seedance 2.5. Long takes drift, so write timed beats in the prompt ("0-5s: ..., 5-12s: ...") and add one continuity line that repeats the subject, outfit and setting.

For chained clips, each clip starts on the last frame of the one before, so the joins don't show. Each link can use a different model. Attach a [character sheet as a reference](/blog/character-set-prop-sheets) to every link to slow the drift.

For a sequence of shots, you plan the cuts, and viewers read the cuts as a story. The [multi-shot guide](/blog/multi-shot-ai-video) shows how to write the shot list.

### The steps

1. Write the script and split it into beats. For 30 seconds, write about 75 words in six lines of about 12 words, one per 5 second shot. You should have a numbered list of six lines, each short enough to say in 5 seconds.
2. Open the Video tool and generate shot one: 5 seconds, 9:16, from text or a start frame. Check that the first frame shows the subject clearly, because every later step depends on it.
3. Continue from the last frame only where a shot must run longer. Save the clip's last frame, set it as the start frame of a new 5 second generation, and prompt only what happens next. The guide to [image-to-video prompts](/blog/image-to-video-prompts) covers the wording. Stop after four or five links, and if you're unsure, make a new shot instead.
4. Review every join before you build further. Play the last second of one clip and the first second of the next, and compare five things: direction of movement, the person's face and clothes, light, speed and background. If one fails, trim the clip at that point and start a cut there, or regenerate from the start frame with the character sheet attached.
5. Open Trim and cut dead frames from the start and end of each clip. If a moment needs more time, open Speed and set it below 1x to stretch it. Speed [changes a clip from 0.5x to 2x](/changelog), with the pitch kept.
6. Open Join clips and add the trimmed clips in script order. Play the result once: you should see six 5 second shots as one video of about 30 seconds.
7. Open Sound and mute the audio each clip generated. In Speech, paste the full 75 word script and choose one voice. In Music, make one track to sit under the voice, then put both under the joined video so the sound doesn't change when the picture does.
8. Run Caption on the joined video after the voice is in. The captions follow the words of that single voiceover, so they stay in time across every cut.

For a 60 second video, plan six 10 second shots or four 15 second shots and a voiceover of about 150 words.

### A worked example

A 30 second 9:16 product video for a ceramic mug starts from a 75 word script in six lines. In the Video tool, generate six 5 second shots: steam rising, a hand lifting the mug, a close-up of the glaze, the mug on a desk, a pour, and a shelf shot.

Trim about half a second from each end, join the six clips, and add one Speech voiceover and one Music track. Caption goes on last. Because each cut resets drift, no shot has to match the one before it exactly.

If a generated person appears in any clip, don't present them as a real customer. Turn on the platform's AI-content label when you post.

You can test the plan before you build all six shots. [Make your first video](/app/sign-up) from the script and compare the result with your shot list.

## Common mistakes when making a longer AI video

Longer AI videos usually go wrong in seven ways, and each one has a fix in the Video tool, Trim, Sound or Join clips.

1. You chain many extensions in a row. Each extension starts from the end of the previous clip, so small changes in face, outfit, speed and background add up with every link. Joined shots don't add drift this way, because each shot starts clean from its own start frame. Switch to a new first frame or cut to a new shot before you reach four or five links.

2. You let the clip set the length. Take the duration from the voiceover instead: a 75 word script runs about 30 seconds. Fill that with 6 second shots and you need 5; with 10 second shots you need 3.

3. You skip the join check. Run the five-point comparison from step 4 at every join. If one has drifted, trim a few frames off the end of the first clip in Trim, match pace with Speed, or regenerate the second clip from a start frame taken from the first.

4. You keep each clip's own audio. Generated sound changes in voice, room tone and loudness from clip to clip. Mute the clips with Sound, then put one voiceover and one music track under the joined video.

5. You shoot one long take with no beats. A single 30 second shot gives the viewer no new image to react to. Change the shot every 5 to 10 seconds and put the hook in the first one. The notes on [viral content principles](/viral-content-principles) cover hooks and retention.

6. You draft every shot at the final tier. Draft each shot cheaply and finish only the ones you keep, following the steps in [draft then finish an AI video](/blog/draft-then-finish-ai-video).

7. You show a generated person as a real customer. A presenter in an extended or joined clip is still generated, so never present it as a real testimonial or review.

AI-content labels apply to long videos as well as short ones. Read TikTok's post on [labels for AI-generated content](https://newsroom.tiktok.com/en-us/new-labels-for-disclosing-ai-generated-content), Meta's [approach to labeling](https://about.fb.com/news/2024/04/metas-approach-to-labeling-ai-generated-content-and-manipulated-media/) and YouTube's page on [disclosing altered or synthetic content](https://support.google.com/youtube/answer/14328491) before you post.

## How to check that your longer AI video worked

You check a longer AI video by playing the finished export once, pausing at every cut, then checking total length, audio and labels before you post.

![A woman edits a video on a laptop at a wooden table in a bright studio.](https://cdn.looptake.com/media/blog/make-a-longer-ai-video/inline-2.webp)

1. Play the export and pause one second before and after each cut. Check direction (a subject moving left to right still moves that way), identity (same face, clothes or product), light (same time of day and color), speed (same pace of motion) and background. The join passes when the only change you notice is the camera angle.

2. Fix a drifting join at the cut instead of extending again. Open the clip in Trim, cut a little before the drift starts, and generate the next shot in the Video tool from a clean start frame. A small mismatch in pace can be fixed with Speed.

3. Compare the total length with your plan. If you planned 30 seconds as six 5 second shots, the Join clips total should read 30 seconds. If it's 2 seconds short, add a shot or trim less from the ends.

4. Listen to the whole video with your eyes closed. You should hear one voice and one music level from start to end. If a clip's own audio comes through, mute it in Sound and join again.

5. Run Caption on the joined file, not on single clips. Each word should appear as it's spoken. Run Caption again after any trim, because a trim shifts the timing.

6. Check labels before you post. Turn on the AI-content label in the TikTok, Instagram or YouTube upload screen.

You can re-run any shot that fails a check. Per [Looptake's FAQ](/faq), a failed job costs nothing.

## Frequently asked questions

### How do I make an AI video longer?

Split the script into 5 to 10 second shots and generate each one, extending from a last frame only where a shot must run on. After checking every join, assemble the pieces under one voiceover and one music track with the Video tool, Trim and Join clips.

### How long can one AI video clip be?

In the [Looptake model catalog](/models), most models stop at 8 to 15 seconds, and three go to 30: Wan 3.0, Wan 3.0 Prime and Seedance 2.5. To go past that, use a clip's last frame as the first frame of the next.

### Can I make a 60 second AI video?

Yes. Join six 10 second shots or four 15 second shots with Join clips, which takes up to ten clips, under a voiceover of about 150 words.

### How do I keep the same voice and music across several clips?

Record one voiceover for the whole script and lay one music track under the joined video, instead of keeping each clip's own audio. For the same face, attach a character sheet as a reference and paste one description into every prompt.

### Do I have to label a longer AI video, and what does it cost?

Yes. Platform AI-content labels apply to longer videos too, and a generated person must never pass as a real customer. On cost, [Looptake's pricing](/pricing) says a failed job costs nothing.

## Your next steps

Your first step is a 75 word script for a 30 second video, split into six shots of about 5 seconds each.

Then, this week:

1. Generate the six shots in the Video tool and join them in Join clips.
2. Run the join check at every cut.
3. Add one voice, one music bed and captions.

Before you post, set the AI label and confirm the length is under the platform maximum. When the script is ready, [make your first video](/app/sign-up).
