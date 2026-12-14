---
title: "AI video transitions for short videos: morphs, match cuts and whip pans"
description: "AI video transitions for vertical shorts: a morph from a first and last frame, a match cut from the last frame, a whip pan, and when a plain cut is better."
metaTitle: "AI Video Transitions: Morphs, Match Cuts and Whip Pans"
published: 2026-10-02
updated: 2026-10-31
keywords: [ai video transitions, ai transformation video, outfit change transition ai, match cut ai video, before and after ai video]
related: [camera-moves-for-ai-video, image-to-video-prompts, seamless-looping-ai-video]
image: https://cdn.looptake.com/media/blog/ai-video-transitions/cover.webp
imageAlt: "A woman edits a video on a laptop at a wooden table in a bright cafe."
draft: false
---

AI video transitions are generated clips that join two shots: a morph between start and end frames, a match cut, or a camera move like a whip pan. Mark joins at scene changes, generate a bridge from a start frame, trim it, fix timing with Speed, reframe to 9:16 and join the clips. Default to a plain cut; platform AI labels apply to generated clips.

A 30-second vertical short can hold an outfit change, a kitchen that becomes a street, or a product shot that leads into a lifestyle shot. Cut raw, each of those joins looks abrupt. A generated bridge fixes that, but every generated clip counts against your usage and takes seconds from a short that is already tight.

Only the scene changes in your shot list need a transition. You will be able to decide whether a join needs a generated clip, build one, time it against the voiceover, and check the labels before you post.

## Key takeaways

- A generated transition is generated media: it [counts against your plan's usage](/faq), a failed job returns them, and editing uses none.
- Five scenes with four bridges make nine clips (2n minus 1), and Join clips [takes up to 10](/changelog).
- Each second of bridge is a second less for the voiceover: about 2.5 words at a rule-of-thumb [150 words per minute](https://en.wikipedia.org/wiki/Words_per_minute).
- A generated transition can need an AI label on TikTok, Instagram and YouTube. The check section links each platform's page.

## What you need before you start

You need a shot list with the joins marked, footage for both sides of each join, and a Looptake account. Decide first whether a join needs a generated clip at all.

![A woman sorts camera lenses on a work table in a studio full of plants.](https://cdn.looptake.com/media/blog/ai-video-transitions/inline-1.webp)

| Transition | Definition | A generated bridge adds something when |
|---|---|---|
| Cut | One shot ends and the next starts, with nothing between them. | The shots already agree. Keep the cut. |
| Match cut | Shapes or actions in the two shots line up ([Wikipedia](https://en.wikipedia.org/wiki/Match_cut)). | You can frame both shots alike. Keep the match cut. |
| Dissolve | One image fades into the next ([Wikipedia](https://en.wikipedia.org/wiki/Dissolve_(filmmaking))). | The shots share tone and light. Keep the dissolve. |
| Wipe | One shot replaces another by moving across the frame ([Wikipedia](https://en.wikipedia.org/wiki/Wipe_(transition))). | Subject, place or outfit differ and framing can't match them. A generated whip pan covers the change. |

Wikipedia's [match cut article](https://en.wikipedia.org/wiki/Match_cut) uses the bone-to-spacecraft cut in 2001: A Space Odyssey as an example. That cut needs no generated media.

An AI video transition is a generated clip that connects two shots. The model takes the last frame of clip A (or a start image) and the first frame of clip B (or an end image), then generates the motion between them, such as a morph or a whip pan.

In a vertical short, the last frame of a 9:16 kitchen shot is the start and the first frame of a street shot is the end. The model generates a whip pan between them.

For a morph, both images must share the camera position and framing. Make the start image first in the Image tool. Then make the end image with the start as a reference and one change in the prompt.

Every video model in [Looptake's model catalog](/models) takes a first frame. Grok Imagine Video (all three), HappyHorse 1.0 and 1.1, Wan 2.6, HeyGen Video, Hailuo 2.3 and Gen-4.5 take no last frame.

In the Lab, a model that takes a last frame shows a Last frame slot next to the first frame. The model fills the motion between the two images, and that is a morph. The [image-to-video prompts guide](/blog/image-to-video-prompts) shows how to write that prompt.

Have ready:

- A Looptake account (the Free plan works).
- A shot list with each scene change marked.
- The clips or stills for both sides of every join.
- The tools for the later steps: Video, Trim, Speed, Reframe and Join clips.

A bridging clip is generated media, so it counts against your plan's usage. [Looptake's pricing](/pricing) sets
## How to make AI video transitions: step by step

You make an AI video transition by generating a short bridging clip from the last frame of clip A, then trimming, timing and joining it between the two scenes. The example here is one 30-second vertical short with three scenes and two joins.

1. Mark the joins in your shot list at scene changes only. Keep the hook first: no transition before the hook line lands. You should see two join marks, both after the hook scene.

 Word budgets follow the length: about 37 words for 15 seconds, 75 for 30 and 150 for 60, at 2.5 words a second. If each bridging clip runs 1 second, one join takes 1/15 (6.7%), 1/30 (3.3%) and 1/60 (1.7%) of runtime.

 Total runtime is clip A plus bridge plus clip B, minus anything trimmed, so the voiceover budget shrinks by the bridge length. In the 30-second example, two 1-second bridges leave 28 seconds, about 70 words.

2. Pick a join type for each mark: cut, match cut, dissolve or generated bridge. Generate only where the two shots don't line up. You should end with a list where at least one join says "keep as a plain cut".

3. Save the last frame of clip A as a 9:16 still, open the Video tool and upload it as the start frame. For a morph on a model that takes one, add the first frame of clip B as the last frame.

 Write the prompt in four parts: subject position, camera move, lighting, and what to leave out. For other moves, see the [guide to camera moves for AI video](/blog/camera-moves-for-ai-video). The [guide to looping AI video](/blog/seamless-looping-ai-video) uses the same last-frame technique.

 Before: "a cool transition into the next scene"

 After: "A person seen from behind stands left of center on a sidewalk. The camera whip pans fast to the right and ends in motion blur. Same soft daylight as both clips. No text, no new people, no face close-ups."

 The result should start on your still and end in a blur.

4. Run the same prompt and start frame in the Lab on up to six models, for example Veo 3.1, Kling 3.0, Seedance 2.0, Hailuo 3 and Wan 3.0. Every model is a separate generation that counts against your plan's usage, so compare fewer models when cost matters.

 Judge one join only, with four checks:
 - The subject sits where clip A ends.
 - The light matches.
 - Hands and faces stay stable.
 - The motion lands where clip B starts.

 Each model page lists its clip lengths and aspect ratios. Keep the cleanest result.

5. Open Trim and cut the bridge to the moving part. Cut inside the blur so the join hides, and show the before for 1 to 2 seconds so the after lands. You should see no still frames at either end of the bridge.

6. Open Speed (0.5x to 2x, pitch kept) when the bridge runs too long or too short. A 2-second bridge at 0.5x runs 4 seconds, and at 2x it runs 1 second. Check the new length against your voiceover budget from step 1.

7. Open Reframe and choose 9:16 if the output differs from your start frame. Reframe [also cuts to 1:1, 4:5 and 16:9](/changelog). The preview should fill the vertical frame with the subject still in view.

8. Open Join clips and add the clips in order: scene 1, bridge, scene 2, bridge, scene 3. That is five clips in the example. With room for up to ten clips over one track, Join clips also fits a 60-second short with five scenes and four bridges.

 Play the joined video through, then adjust cuts to the beat with the [guide to AI music for short videos](/blog/ai-music-for-short-videos).

When the Video, Speed, Reframe and Join clips steps match your own shot list, [make your first video](/app/sign-up) and run one join end to end.

## Common AI video transition mistakes and how to avoid them

The most common AI video transition mistakes are warped faces, light jumps, misaligned subjects and generated bridges used where a cut would do, and each one has a short fix.

1. A face or hand warps during a morph. Keep the subject small in the frame, show it from behind or in profile, and shorten the bridge. If it still warps, rerun the same prompt on another model in the Lab, or use a cut.
2. The light jumps between clips. Describe the light of both clips in the prompt, for example "warm window light, late afternoon". You can also use Relight on the start photo, or match tone with Colour look presets.
3. The subject sits in different parts of the frame on each side of the join. Place the subject in the same part of the frame at the end of clip A and the start of clip B. For continuity across shots, see the [multi-shot AI video guide](/blog/multi-shot-ai-video).
4. The first and last frames differ in framing. If the model you use takes a last frame (its model page says so), make that image with the start image as a reference, so distance and angle match.
5. The two frames sit too far apart for the clip length. Give a move across the frame 5 seconds or more, or pick frames that sit closer together.
6. A bridge sits before the hook, or runs longer than the move needs. Put the first join after the hook, then trim to the moving part with Trim.
7. Five transitions land in ten seconds. Use one per idea, at the scene changes you marked in the shot list.
8. Every join gets a generated bridge. Try a plain cut first, then a match cut, then a dissolve, and generate a bridge only when none of them works. Fall back to a plain cut, a match cut or a dissolve whenever the shots already agree on subject, light and angle.
9. A morphing generated face is framed as a real customer or testimonial. Never present a generated person as real, and apply the platform label rules for AI-generated or altered content before you post.

After each fix, play the join at full speed on your phone. The subject should stay in place, the light should hold, and the move should end when the next scene starts.

## How to check that your AI video transition worked

You check an AI video transition by running six short tests on the exported file, five before you post and one after, and each test has a clear pass.

![A woman draws on a tablet at a desk with two monitors and art supplies.](https://cdn.looptake.com/media/blog/ai-video-transitions/inline-2.webp)

1. Watch the join at full speed on your phone with the sound on. Pass: you don't notice where clip A ends, and the face, hands and light hold.

 Then step through the join frame by frame and look for a warped finger, a shifted jawline or a jump in light. Last, check that the cut lands on a beat or a spoken word.

2. Check the runtime arithmetic. Pass: the total length equals the sum of the clips. A 12 second clip, a 4 second bridge and a 14 second clip make 30 seconds.

 By the same rule of thumb, 75 words fill all 30 seconds. If the bridge is silent, the speech has 26 seconds, or roughly 65 words (26 seconds x 2.5 words per second).

3. Confirm the export is 9:16 with no bars. Pass: the picture fills a phone screen from edge to edge. If a bar shows, run Reframe on the clip that causes it and join the pieces again.

4. Check your usage bar. Pass: the change matches the Lab runs and generations you started.

 A failed job costs nothing. It also says editing uses none, so Trim, Speed, Reframe and Join clips should not move the usage bar.

5. Check the labels. Pass: every generated clip that calls for a label carries one.

 TikTok announced [labels for AI-generated content](https://newsroom.tiktok.com/en-us/new-labels-for-disclosing-ai-generated-content), and Meta describes [its approach to labeling AI-generated content](https://about.fb.com/news/2024/04/metas-approach-to-labeling-ai-generated-content-and-manipulated-media/) on Instagram and Facebook.

 YouTube asks for an [altered or synthetic content disclosure](https://support.google.com/youtube/answer/14328491). On each platform's page, check what must be labeled, how the label appears and what disclosure the platform expects.

 A bridge that shows realistic generated people, places or events can trigger a label. A plain cut or dissolve made in an editor doesn't generate media. Label a generated transition when in doubt, and never show a generated person as a real customer.

6. After posting, open the platform's analytics and find the join second on the retention curve. Pass: the line continues smoothly through the join. A sharp drop at that second means the bridge costs you viewers, so trim it or swap it for a cut.

## Frequently asked questions

### Do AI video transitions cost money?

Yes, when you generate a bridging clip. Each model call counts against your plan's usage: you see [the price before you run](/pricing).

[Looptake's FAQ](/faq) says a failed job costs nothing. Editing, including trimming, speed changes, reframing and joining clips, uses none.

### How long should an AI video transition be?

Plan 4 to 6 seconds for a morph. A camera transition needs under a second of blur. A 5-second bridge is a third of a 15-second short, a sixth of a 30-second one and a twelfth of a 60-second one. Trim the clip to the move and cut the rest.

### Do I have to label a video with an AI-generated transition?

Check each platform's label before you post, because a generated clip can count as AI content. TikTok has [labels for AI-generated content](https://newsroom.tiktok.com/en-us/new-labels-for-disclosing-ai-generated-content), and YouTube covers [altered or synthetic content](https://support.google.com/youtube/answer/14328491).

For Instagram and Facebook, read [Meta's approach to labeling AI content](https://about.fb.com/news/2024/04/metas-approach-to-labeling-ai-generated-content-and-manipulated-media/).

### Can I make a transition between two photos?

Yes, on a model that takes a last frame. Put one photo in the first frame slot and the other in the last frame slot, and describe the motion in the prompt. In the [Looptake model catalog](/models), 17 of the 26 video models take a last frame.

### When should I use a plain cut instead?

Use a cut whenever the two shots already agree on subject position and light. If a morph warps, shorten the bridge, then rerun it on another model in the Lab. Next try a match cut or a dissolve, and if none holds, cut.

## Next steps: add your first AI video transition

1. Open one script today and mark every scene change. For each join, decide whether the two shots already agree, so a plain cut works, or whether the join needs a bridge. Keep the first join after the hook.
2. Make one morph or match cut on your next post. Generate the bridge in the Video tool from a start frame, run the same prompt in the Lab and compare the models on that single join.
3. Trim the winner to the moving part, set Speed, reframe to 9:16 and place it between the two scenes with Join clips.
4. Check the AI-content label setting on TikTok, Instagram or YouTube before you publish, and apply it wherever a generated clip calls for it.

When that one join plays cleanly on your phone, repeat the process at the next scene change. [Make your first video on Looptake](/app/sign-up).

## Sources

[Match cut - Wikipedia](https://en.wikipedia.org/wiki/Match_cut) · [YouTube Help: disclosing altered or synthetic content](https://support.google.com/youtube/answer/14328491)
