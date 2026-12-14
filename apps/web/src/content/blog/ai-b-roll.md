---
title: "AI B-roll: shots for a talking-head video that you did not film"
description: "Make AI b-roll for a talking-head video: split the script into one line per shot, write a six-part prompt per line, compare models, join the clips and label them."
metaTitle: "AI B-Roll: Shots for a Talking-Head Video You Did Not Film"
published: 2026-10-05
updated: 2026-10-31
keywords: [ai b-roll, ai b-roll generator, b-roll for talking head video, ai cutaway shots, generate b-roll from script]
related: [image-to-video-prompts, ai-video-looks, draft-then-finish-ai-video]
image: https://cdn.looptake.com/media/blog/ai-b-roll/cover.webp
imageAlt: "A woman works on a laptop with a camera beside her at a cafe window table."
draft: false
---

AI b-roll is cutaway footage generated from a text prompt or a start frame. To make it, split your script into one line per shot, write one prompt per line, run each prompt through several video models, keep the best clip and label the post as AI-generated. At about 150 words per minute, a 25 second script is about 60 words, which gives you 4 to 6 shots.

You have a voiceover or a talking-head take and nothing to show while each line is spoken, so the video sits on one frame. Solo creators, faceless channel owners and ecommerce sellers run into this on almost every script.

You turn a 25 second script into a table of line, shot type and prompt, generate a clip for each line, and post the video with the right AI label.

## Key takeaways

- Use AI for shots that are impossible, expensive or unsafe to film. Film real product demos and real customers yourself.
- Keep one model and one Look for every shot, and change only the prompt.
- A generated person is never a customer, and platform AI labels apply.
- Each clip costs [the price shown before the run](/pricing), so cheaper models make cheaper drafts.

## What you need before you start making AI b-roll

Before you make AI b-roll, you need a finished script or voiceover, a target length, and a rule for choosing a source for each shot.

![A woman plans shots at a kitchen table with printed photos, sticky notes and a camera.](https://cdn.looptake.com/media/blog/ai-b-roll/inline-1.webp)

[Wikipedia defines B-roll](https://en.wikipedia.org/wiki/B-roll) as "supplemental or alternative footage intercut with the main shot". The main shot is called A-roll.

In a talking-head video, A-roll is the person speaking to camera. In a faceless video, the voiceover carries the story and every visual is b-roll.

In a short vertical video, b-roll does three jobs:

- It covers a cut.
- It illustrates the line being spoken.
- It hides a jump edit, where you removed a pause or a flubbed word.

[YouTube Help](https://support.google.com/youtube/answer/10059070) says Shorts can be "up to 3 minutes" long. Pick a target well under that limit, such as 25 seconds, and split the script into 4 to 6 lines with one visual each.

### Choose a source for each shot

- Use stock for generic establishing shots, such as a city street at dusk, when nothing in the shot has to match your brand.
- Use AI for shots that are impossible, expensive or unsafe to film, such as a storm over a harbor, a drone pass through a warehouse, or a process too dangerous to film.
- Film real product demos and real customers yourself.

The same split works for faceless channels and ecommerce stores. The [complete guide to faceless video content](/blog/ultimate-guide-to-faceless-video-content) covers the formats those channels use.

### Cost and time

[Looptake's pricing page](/pricing) states that a failed job costs nothing.

 The work is splitting the script, writing one prompt per line, generating a round of clips, and picking one clip per line.

## How to make AI b-roll for a talking-head video, step by step

To make AI b-roll for a talking-head video, split the script into lines, write one prompt per line, compare clips from several models, then trim and join the keepers in script order. A 25 second talking-head video with a voiceover needs five cutaways of about 5 seconds each.

1. Count the words and split the script. Looptake plans scripts at about 150 words per minute, close to the [150 to 160 words per minute](https://en.wikipedia.org/wiki/Words_per_minute) recommended for audiobooks. That is 2.5 words per second, so a 25 second script holds about 60 words (2.5 x 25). Split those 60 words into five lines of about 12 words each.

 Each line takes about 5 seconds to say, so plan a 5 to 6 second clip per line and trim the extra second later. When it worked, you have five lines and none runs past 15 words. Cut any longer line in two.

2. Assign one visual and one shot type (wide, medium or close) to each line, and write them into a table. Here is an example for a script about a morning coffee routine:

| Line | Shot type | Prompt |
|---|---|---|
| 1. Mornings start in a rush (5 s) | Wide | Wide shot, people walking toward a bakery on a quiet street, slow push forward, early morning, soft overcast light, 5 seconds |
| 2. The kettle is already on (5 s) | Medium | Medium shot, kettle on a stove in a small kitchen, steam rising, still camera, window light, 5 seconds |
| 3. Pour slowly over the grounds (5 s) | Close | Close shot, hot water poured over ground coffee in a glass server, slow pour, kitchen counter, soft light from the left, 5 seconds |
| 4. Give it a minute to settle (5 s) | Close | Close shot, coffee dripping into a glass, steam drifting, kitchen counter, warm window light, 5 seconds |
| 5. Then drink it before it cools (5 s) | Medium | Medium shot, hands lifting a mug at a wooden table, gentle camera drift, morning daylight, 5 seconds |

 You should see no two rows with the same shot type next to each other, except where the subject changes.

3. Write each prompt with six parts: subject, framing, motion, setting, light and duration. A vague prompt leaves the model to guess the other five.

 Before: "Coffee being made."

 After: "A hand pours hot water over ground coffee in a glass server. Close shot. Slow pour, steam rising. Small home kitchen counter. Soft window light from the left. 5 seconds."

 Before: "A busy street in the morning."

 After: "A few people walk toward a bakery on a quiet street. Wide shot. Camera pushes forward slowly with slight handheld drift. Early morning. Soft overcast daylight. 5 seconds."

 Match the light of your talking head in every prompt, and add "slight handheld drift" when the talking head is handheld. Apply one Look to every cutaway (see [how Looks work](/blog/ai-video-looks)).

4. Choose text-to-clip or image-to-clip in the Video tool. Text-to-clip generates motion from the prompt. Image-to-clip animates a start frame you supply.

 When the product is real, send a photo of it as the start frame and prompt only the motion: a pour, a turn, a splash. The [image-to-video prompt guide](/blog/image-to-video-prompts) has examples.

 Each model page lists its clip lengths and frame shapes. [Veo 3.1 Lite](/models/google/veo-3.1-lite), for example, makes clips of 4 to 8 seconds. Pick 9:16.

 B-roll needs no dialogue, so turn Sound off in the video settings when a voiceover plays on top. You should see a vertical clip that matches your line length.

5. Run the first prompt through Lab compare, which runs one prompt on up to six models side by side. Use three or four low-cost video models such as Veo 3.1 Lite or Seedance 1.5 Pro, and keep the clip with the cleanest motion. For product shots, try Kling 3.0 Pro.

 Keep that one model and one Look for every remaining shot, and change only the prompt. Draft at the cheapest tier and finish only the keepers (see [draft, then finish](/blog/draft-then-finish-ai-video)).

 Name each download after its line, for example line3-close-pour. A failed job costs nothing ([Looptake FAQ](/faq)).

6. Trim each clip to its line with Trim, then put the clips in script order with Join clips. Join clips takes up to ten clips and puts a track under them, so five clips leave room for five more.

 Play the result with your voiceover on top. Each cut should land on the end of a line, and the whole video should run about 25 seconds.

If you'd rather start from one sentence and get a finished short, the [AI video generator](/ai-video-generator) builds the script, visuals, voice and captions together. To generate each clip yourself, [make your first video](/app/sign-up) and open the Video tool.

## Common AI b-roll mistakes and how to avoid them

Most AI b-roll mistakes come from skipping the shot plan or the disclosure step, and each one has a short fix.

1. Stretching one clip over several lines. One clip held across three sentences reads as a frozen frame. Cut to a new clip at each line.
2. Writing a vague prompt. "A kitchen" leaves framing and motion to chance. Name the subject, framing, motion, setting, light and duration: "Medium shot, a cook slides dough into a brick oven, slow push in, warm window light, 5 seconds."
3. Using AI for a real product demo. A generated clip can show the product doing things it doesn't do. Film the product yourself and use AI for the scene around it, such as a warehouse aisle or a street at dawn.
4. Showing a generated person as a customer. AI b-roll shows scenes and products, and a generated presenter is a generated person, never a customer.

 [The FTC's press release](https://www.ftc.gov/news-events/news/press-releases/2024/08/federal-trade-commission-announces-final-rule-banning-fake-reviews-testimonials) on its final rule banning fake reviews and testimonials says the rule covers testimonials that misrepresent that they are "by someone who does not exist, such as AI-generated fake reviews". Use footage of real customers, with their permission, for testimonials.
5. Skipping the platform label. [YouTube Help](https://support.google.com/youtube/answer/14328491) says creators must disclose content that is "meaningfully altered or synthetically generated" when it seems realistic. [TikTok's newsroom](https://newsroom.tiktok.com/en-us/new-labels-for-disclosing-ai-generated-content) announced a tool to "help creators label their AI-generated content". Switch the label on when you upload.
6. Assuming you hold full copyright over a clip. The [US Copyright Office's report on copyrightability](https://www.copyright.gov/ai/Copyright-and-Artificial-Intelligence-Part-2-Copyrightability-Report.pdf) says "prompts alone do not provide sufficient human control" to make you the author of the output.

 The report also says authors can claim the "creative selection, coordination, or arrangement of material in the outputs", so your script and your edit can be yours. Read the model provider's terms before you rely on a clip.
7. Mixing looks between clips. A glossy clip next to a grainy one shows that the footage was assembled. Reuse the same light and lens words in every prompt, and apply one color treatment to the finished video.

## How to check that your AI b-roll worked

Check AI b-roll with four tests: a muted watch, a clip inspection, a label check and a paired post.

![A woman in a kitchen looks at a grid of video clips on a tablet.](https://cdn.looptake.com/media/blog/ai-b-roll/inline-2.webp)

1. Watch the video with the sound off. Read the captions and confirm that each spoken line has a matching visual. You should see a new picture at every line, and no clip should stay on screen after its line ends.
2. Scrub through each clip at half speed. Look for warped hands, garbled text on signs and packaging, and objects that change shape or drift between frames. Regenerate any clip that fails, and remove lettering from the prompt if text keeps coming out wrong.
3. Open the posted video and confirm the AI label or disclosure appears on it. If it's missing, set it in the post's settings before you share the link.
4. Post two versions of the same script, one with cutaways and one held on a single frame. After both have been live for the same number of days, compare average watch time and retention in TikTok, Instagram or YouTube analytics, or in Looptake Analytics if you post through it.

A real difference shows up as the cutaway version keeping more viewers through the middle of the video and a longer average watch time. Close numbers mean the cutaways changed little.

One pair of videos is weak evidence, because the hook, topic and posting time also move results. Repeat the test on three or four scripts before you change your routine. For the other levers on retention, see the [viral content principles](/viral-content-principles).

## Frequently asked questions

### Do I have to label AI-generated b-roll?

Often, yes. Label any clip that shows a realistic person or event that did not happen. TikTok, YouTube and Meta each set their own label conditions, so read the help center of every platform you post to before you publish.

### Can I use AI b-roll in an ad with a customer review?

Yes, for scenes and products, such as a kitchen, a street or a warehouse. The reviewer on screen and the words they speak must come from a real customer, because a generated person can't stand in for one. If you use an [AI UGC presenter](/ai-ugc), present it as a presenter, and film real product demos.

### What is the difference between image-to-clip and text-to-clip?

Image-to-clip starts from a frame you supply and animates it, so the first frame fixes the look. Text-to-clip builds the whole shot from your prompt alone, so subject, framing and motion all come from the words. Use image-to-clip when a product must look the same in every shot.

### How long should each b-roll clip be in a 25 second video?

Aim for 4 to 6 seconds per clip. With 5 lines, 25 seconds divided by 5 gives 5 seconds per clip. Cut to a new clip at each line.

### What does AI b-roll cost?

Each model has its own price, so the cost follows the model you pick. The [pricing page](/pricing) lists the plans.

## Next steps for your AI b-roll

Take one script through every step before you change your routine.

1. Today, count the words in one script, split it into 4 to 6 lines and fill in the shot table, with one prompt per line.
2. This week, run each prompt through Lab compare and keep the best clip for every line. Join the clips in order, then post with the platform's AI label where it applies.
3. After a few posts, open the platform's analytics and compare retention on videos with cutaways against videos without them.

[Make your first video](/app/sign-up) and check which shots hold viewers.

## Sources

[B-roll - Wikipedia](https://en.wikipedia.org/wiki/B-roll) · [Upload YouTube Shorts - YouTube Help](https://support.google.com/youtube/answer/10059070) · [FTC: final rule banning fake reviews and testimonials](https://www.ftc.gov/news-events/news/press-releases/2024/08/federal-trade-commission-announces-final-rule-banning-fake-reviews-testimonials) · [YouTube Help: disclosing altered or synthetic content](https://support.google.com/youtube/answer/14328491) · [TikTok: new labels for disclosing AI-generated content](https://newsroom.tiktok.com/en-us/new-labels-for-disclosing-ai-generated-content) · [Copyright and Artificial Intelligence, Part 2: Copyrightability](https://www.copyright.gov/ai/Copyright-and-Artificial-Intelligence-Part-2-Copyrightability-Report.pdf)
