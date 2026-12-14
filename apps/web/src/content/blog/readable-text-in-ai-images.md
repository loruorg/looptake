---
title: "How to get readable text in AI images"
description: "How to get text in AI images that reads: five prompt rules, which catalog models handle text, how to repair a misspelled word, and when to add the words yourself."
metaTitle: "How to Get Readable Text in AI Images"
published: 2026-09-11
updated: 2026-10-31
keywords: [text in ai images, ai image with text, ai poster generator with text, ai image spelling, ai generated sign text]
related: [best-ai-image-model-for-product-photos, how-to-prompt-realistic-ai-photos, caption-styles-for-short-videos]
image: https://cdn.looptake.com/media/blog/readable-text-in-ai-images/cover.webp
imageAlt: "A printmaker checks a print with a loupe at a long table in a bright print studio."
draft: false
---

For text in AI images, pick one of three routes: put a short quoted string in the prompt, regenerate or crop out garbled text, or add the exact wording on top afterward. Quote the literal words, keep the string to a few words, state placement and style, and check the spelling letter by letter. Brand names, prices and long lines go on afterward as an overlay.

This is for solo creators, small brands and ecommerce sellers whose poster, product label or thumbnail comes back from the generator with one word misspelled, on the day it has to go out.

By the end you can choose a route for each piece of text, write a prompt that spells, repair a bad render and check the result at phone size before it goes into a vertical video.

## Key takeaways

- Video models redraw every frame, so generate clips without text and add the words as captions.
- Send one prompt to several models in a single run and keep the render that spells correctly.
- Small sizes, non-Latin scripts and curved surfaces stay unreliable, and a second-language string needs a speaker to check it.
- Spoken lines and on-screen text share one word budget: about 50 words for a 20 second clip at a planning pace of 150 words per minute.

## What you need before you start

Before you start, you need two or more image models, an editor for overlays, a phone for previewing, and a clear idea of why image models misspell.

![A woman leafs through design books and sketches at a wooden desk by a window.](https://cdn.looptake.com/media/blog/readable-text-in-ai-images/inline-1.webp)

Many text encoders read a prompt as whole-word or sub-word pieces. The model never sees individual letters, so it draws each word as a set of shapes.

[An ACL 2023 paper](https://aclanthology.org/2023.acl-long.900/), "Character-Aware Models Improve Visual Text Rendering" by Rosanne Liu and coauthors, reports that popular text-to-image models "lack character-level input features, making it much harder to predict a word's visual makeup as a series of glyphs."

The authors trained image models both ways and report that character-aware variants "outperform their character-blind counterparts across a range of novel text rendering tasks." For your work, that means short strings and a letter-by-letter check on every output.

Text in AI images covers three separate jobs, and each has its own fix:

1. Render text inside the image by quoting the words in the prompt.
2. Fix garbled text in an image you already have by regenerating, cropping the text out or covering it.
3. Add text on top afterward by typing the words in an editor.

Have these ready:

- Access to two or more image models. Looptake's catalog describes these models in terms of text and layout:
 - [GPT Image 2.5 Flare](/models/openai/gpt-image-2.5-flare): "Photoreal people, candid phone looks and legible text"
 - [GPT Image 2.5 Sunburst](/models/openai/gpt-image-2.5-sunburst): "Exact products, layouts and edits that follow the brief"
 - [GPT Image 2](/models/openai/gpt-image-2): "Reliable all-rounder with good text"
 - [Qwen Image 3 Pro](/models/qwen/qwen-image-3-pro): "Dense text and layouts"
 - [Recraft V4.1](/models/recraft/recraft-v4.1): "Design, posters and brand graphics"
- A text or video editor for overlays.
- A phone, to preview the result at the size viewers see it.

Open your image tool with at least two of these models loaded, so one prompt can go to each of them.

## How to get text in AI images: step by step

You get readable text into an AI image by deciding who writes each word, prompting with the exact words in quotes, comparing several models, and keeping text off any frame a video model redraws.

1. Decide who writes each piece of text. Prompt the model only for a short string or one headline, and put everything else on the overlay list. When you finish, you have a list of every text on the image, each marked "prompt" or "overlay".

2. Write the prompt with five rules. Each rule has an example.
 - Put the exact words in quotes. `A neon sign that says "OPEN LATE"` gives the spelling. `a neon sign saying it is open late` lets the model choose the words.
 - Keep each text to one to six words.
 - Say where the text goes: "centered at the top of the poster" or "on the price tag hanging from the handle".
 - Say how it looks: "bold condensed sans-serif, white, all caps".
 - Limit the image to two text blocks.

 A full prompt looks like this:

 `A small paper sign taped to a cafe window that says "BACK IN 5 MIN", handwritten in black marker, morning light, phone photo.`

 The quoted text is 4 words and 13 characters, inside the one-to-six-word limit. The render should show a window sign that reads BACK IN 5 MIN with no extra or missing letters. If a letter is wrong, regenerate before you rewrite the prompt.

3. Match quality to the job. Where a model has a quality setting, test the layout at low quality. Then render small text, such as a price tag or an ingredient line, at high quality. The final render should keep the same layout, with clean edges on the small letters.

4. Send the same prompt to several image models in one run. In Looptake, open Lab, pick several image models from the [models list](/models), and paste the full prompt once. It goes to every model you picked.

 Read each result letter by letter against BACK IN 5 MIN. Discard any render with a swapped or invented letter. Save the winning model's name with the prompt, so the next sign starts from the model that worked. To keep working on the winner, the Image tool makes pictures from a prompt or a reference.

5. Make video and thumbnails without model-drawn text. Video models redraw every frame, so small text warps as the clip plays. Generate the clip with no text, then add the words as captions or timed on-screen text. The letters should hold steady on every frame.

 For timing and typography, see our post on [text-based video formats for TikTok](/blog/text-based-video-format-for-tiktok) and our guide to [caption styles for short videos](/blog/caption-styles-for-short-videos).

 For a thumbnail, plan three to five big words and one face or object. Generate the image with empty space where the words go, then add the words yourself. The lettering should sit on a clear area.

6. Reframe to 9:16 and place the text. In Looptake, Reframe converts a clip to 9:16, 1:1, 4:5 or 16:9. Check the vertical video aspect ratio, resolution and safe zone guidance in the TikTok, Instagram and YouTube help centers.

 Keep text clear of the areas where each app shows its buttons, captions and account name. Every line should sit inside the safe zone for each platform you post to.

When your overlay list is ready, [make your first video](/app/sign-up) with the words added as captions.

## Common mistakes with text in AI images and how to avoid them

Most mistakes with text in AI images come from asking the model to draw too much text, and each has a fix that ranges from a quick rerun to a clean overlay.

1. Too many words in the prompt. Cut the text to one headline of a few words and add everything else in an editor. The model draws a short string cleanly more often than a long one.
2. Text outside quotation marks. Put the literal words in straight quotes and describe placement and style outside them, for example: a shop sign reading "OPEN LATE" in white capitals above the door.
3. Long lines or prices rendered by the model. Leave them out of the prompt and type them on top in an editor, where every digit stays exactly as you typed it.
4. Accepting a near-correct spelling. If a letter looks off at full size or at thumbnail size, treat the image as wrong and fix it.
5. Generated people or invented signage used as proof. A generated shopper holding a sign is not a customer, and a made-up storefront is not evidence that a business exists. Never present either as a testimonial or a real event.

When the text is wrong, repair it in this order:

1. Run the same prompt again. Errors often differ from run to run, so one wrong letter may not come back.
2. If the same error appears every time, change the word order or split the text into two shorter lines, then run it again.
3. If the image is almost perfect, use an edit model such as Nano Banana 2.1 or GPT Image 2.5 Sunburst. Attach the image as a reference and ask it to change that one word. Then check the rest of the image for changes.
4. If the text still fails, crop it out of the frame or cover it with a clean overlay in an editor, then type the exact words in a plain font. For video, add the words as captions or on-screen text, as in the [text-based video formats for TikTok](/blog/text-based-video-format-for-tiktok).

Text in generated images is unreliable at small sizes, in non-Latin scripts and on curved surfaces such as bottles, mugs and rolled banners. For those cases, skip the model's text and use an overlay.

If a string in another language does appear in the image, have a speaker of that language read it before you post. A spell checker can't vouch for letters the model drew as shapes.

AI labels are a separate step after the image is done. TikTok ([AI-generated content label](https://newsroom.tiktok.com/en-us/new-labels-for-disclosing-ai-generated-content)), Meta (["AI info" label](https://about.fb.com/news/2024/04/metas-approach-to-labeling-ai-generated-content-and-manipulated-media/)) and YouTube ([altered or synthetic content](https://support.google.com/youtube/answer/14328491)) each set their own rule on when realistic AI-generated content needs a label. Apply the label whenever the platform's current rule says your content needs one.

## How to check that text in AI images is readable

Checking text in an AI image takes five passes before you post: letters, viewing size, contrast, platform interface and word count.

![A man holds up a printed proof over a table covered with layout sheets.](https://cdn.looptake.com/media/blog/readable-text-in-ai-images/inline-2.webp)

1. Read each word letter by letter. Point at every letter and compare it with your script. You should find no swapped, doubled or missing letters. If the image has a second language, ask a speaker of that language to read it, because you can't proofread a script you don't read.
2. Shrink the image to the size a viewer sees. Zoom out to thumbnail size, or hold your phone at arm's length. You should read the headline without squinting. If you can't, cut words or enlarge the text.
3. Measure contrast against the busiest part of the background. [WCAG success criterion 1.4.3](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum.html) from the W3C (Contrast, Minimum) requires text to have "a contrast ratio of at least 4.5:1" against its background, with a lower bar of 3:1 for large-scale text.

 Sample the text color and the lightest or darkest patch behind the letters, then enter both in a contrast checker. If the ratio falls short, put a solid or semi-opaque band behind the text.
4. Preview the 9:16 frame in the platform's own preview. Open the draft in TikTok, Instagram Reels or YouTube Shorts and look where the account name, caption and action buttons sit. Every letter should stay visible with the interface on screen. Move any line that a button or caption covers toward the middle of the frame, away from the bottom edge and the right side.
5. Count the words against your budget. Plan with a pace of about 150 words per minute: a 20 second clip holds 150 x 20 / 60 = 50 words. Spoken lines and on-screen text share that budget. Paste your text into the [free caption length checker](/caption-length-checker) to get a count.

If any check fails, fix the text with an overlay or regenerate the image, then run all five checks again from the first one. A change to size or position can break a pass that worked before.

## Frequently asked questions

### How do I get readable text in AI images?

Put the exact words in quotation marks, keep them to a few words, and say where the text sits and how it looks. Send that prompt to several models and keep the correct spelling. Add brand names and prices afterward as an overlay.

### Why does AI spell words wrong in images?

Generators draw letters as shapes, and the text encoder reads your prompt in word pieces rather than single letters. Short strings fail less often than long lines, and small or curved text fails first.

### Which AI image models handle text well?

No model spells right every time. Run one prompt through GPT Image 2.5 Flare, GPT Image 2, Qwen Image 3 Pro and Recraft V4.1 in Looptake's Lab, then keep the output that spells correctly. For labels and packaging, see [the best AI image model for product photos](/blog/best-ai-image-model-for-product-photos).

### Can I fix garbled text in an image I already have?

Yes, in three ways. Regenerate with a shorter quoted string, crop the text area out of the frame, or cover it with a clean overlay and type the correct words on top. Then recheck every letter at thumbnail size.

### Do I need to label an AI image with text on TikTok, Instagram or YouTube?

The rules differ by platform, so read each app's current AI-content help page before you post. Label realistic generated people or scenes. A generated person must never pose as a real customer, and invented signage must not pass as evidence.

## Your next steps with text in AI images

Your next step with text in AI images is to sort the text on your current image into prompt and overlay, then test the prompt across models.

1. Pick the route for the image in front of you: prompt, repair or overlay. Write the quoted string exactly as it should read.
2. Run that prompt through several models in the Looptake Lab. Proofread the winner at thumbnail size and save its model name with the prompt.
3. Set up a routine for your 9:16 videos: generate each image with no text, then add the words as captions, so spelling never depends on the model.

To see the whole flow, describe one video in a sentence and let the [AI video generator](/ai-video-generator) turn it into a 9:16 short with captions. [Make your first video](/app/sign-up), then check the captions at thumbnail size before you post.

## Sources

[Character-Aware Models Improve Visual Text Rendering (ACL 2023)](https://aclanthology.org/2023.acl-long.900/) · [Understanding Success Criterion 1.4.3: Contrast (Minimum) | WAI](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum.html)
