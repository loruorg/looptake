---
title: "AI dubbing: translate a video and keep the speaker's voice"
description: "AI dubbing in nine steps: write the source under its word budget, run Language swap with consent, check timing, lips and captions, then test one language first."
metaTitle: "AI Dubbing: Translate a Video and Keep the Speaker's Voice"
published: 2026-10-29
updated: 2026-10-31
keywords: [ai dubbing, dub video into another language, translate video with same voice, ai voice translation, language swap video]
related: [pick-an-ai-voice, make-a-photo-talk, how-to-add-captions-to-short-videos]
image: https://cdn.looptake.com/media/blog/dub-a-video-and-keep-the-voice/cover.webp
imageAlt: "A woman and a man stand at a desk with two microphones and a computer, ready to record."
draft: false
---

AI dubbing is a four-stage pipeline: it transcribes the speech, translates each line to fit its time slot, speaks it in the speaker's cloned voice or a stock voice, and mixes it over the original track. For a short 9:16 clip, rewrite the script, check timing against the original, and check platform AI labels. The speaker must consent to voice cloning.

You have a 9:16 clip that works in one language on TikTok, Instagram Reels or YouTube Shorts. You want it in another language without re-filming or hiring a voice actor.

By the end, you will have one clip dubbed in the speaker's own voice, checked line by line, labeled where the platform requires it, and ready to post as a single-language test.

## Key takeaways

- Write the source script under the clip's word budget, because the translation often needs more words than the original.
- Test first: dub one clip into one language with Language swap in the Looptake Lab, then add more languages.
- Audio-only dubbing often passes at phone size for a talking head. Lip sync needs one person on camera.
- Every finished run is billed, so fix the script before you run the job again.

## What you need before you start AI dubbing

Before you start AI dubbing, you need to know the four stages a dub passes through, because each stage fails in its own way and needs its own check.

![A woman with headphones sits at a desk with a phone on a small tripod and a microphone.](https://cdn.looptake.com/media/blog/dub-a-video-and-keep-the-voice/inline-1.webp)

Speech recognition transcribes the original audio. Machine translation rewrites the script in the target language. Speech synthesis or voice cloning reads it aloud, and a mixer places the new voice over the original background audio.

### Where each stage fails

1. Transcription fails on music under speech, overlapping speakers, strong accents and brand names. Read the transcript first. When you record, leave pauses between sentences, because each pause gives a segment a clean edge.
2. Translation fails on idioms, jokes, product names and length. A literal line can run past its time slot.
3. Synthesized or cloned speech fails on pronunciation, emotion and clips with little clean source audio. Listen for mispronounced names.
4. Mixing fails when music and voice compete or the original voice leaks through. Play the result at phone volume.

### A documented example

[Looptake's Language swap docs](/developers/docs/lab) describe all four stages. The source can be up to 300 seconds and the tool makes one item per target language.

Each item transcribes with Whisper Large V3 Turbo, and a chat model translates each segment to fit its slot. The tool then fits each line with tempo between 0.85x and 1.25x.

The dub is mixed over the original track at about -18 dB, so music and room sound stay.

The voice is cloned from a clean slice of the source when the speech model can clone. [S2.1 Pro](/models/fish-audio/s2.1-pro) and [HeyGen Voice](/models/heygen/heygen-voice-1) are two speech models that clone a voice. With a model that can't clone, [pick a stock voice](/blog/pick-an-ai-voice).

### Consent comes first

In many countries, [personality rights](https://en.wikipedia.org/wiki/Personality_rights) let a person stop unauthorized uses of their identity, and that includes their voice. Cloning a voice without permission creates legal exposure.

Dub only your own voice, or a voice whose owner agreed in writing. For anyone else, use a stock voice.

## How to do AI dubbing: step by step

AI dubbing a short 9:16 clip takes nine steps in the Looptake Lab, and each step ends with something you can check.

1. Pick one source clip, shorter is simpler, with one speaker and little music under the voice. You should hear every word clearly on phone speakers.
2. Count the words in the source against a word budget. Looptake plans scripts at about 150 words per minute, close to the [150 to 160 words per minute](https://en.wikipedia.org/wiki/Words_per_minute) recommended for audiobooks. At that pace a 30 second clip holds about 75 words (150 x 30 / 60). Some languages need more words for the same idea, so a source that already fills its budget leaves the dub no room. Cut the source script or leave a pause after long lines, and record again if you need to. The source should sit a little under its budget.
3. Open Language swap in the Lab, add the clip and pick one target language. Leave "Keep the speaker's voice" on only for a speaker who agreed to it. Otherwise pick a stock voice; [how to pick an AI voice](/blog/pick-an-ai-voice) compares them. You should see the clip, the language and the voice set before you run.
4. Decide between audio-only and lip-synced. Audio-only replaces the voice while the lips still move for the original words, which often passes at phone size for a talking head. To move the lips too, turn on "Re-sync lips". You should see the quote change, because lip re-sync adds a model per second of the clip.
5. Run it, then play the dub next to the original. The [Lab docs](/developers/docs/lab) say each line is fitted with tempo between 0.85x and 1.25x. A line that needs more speed than that sounds rushed, so cut words from that source line, or leave a pause after it, and run again. No line should trail into the next one.
6. Have the hook checked by a native speaker. Idioms and wordplay rarely carry over, so a hook that needs rewriting means a new source line. The first sentence should still stop the scroll in the new language.
7. Add captions. Turn on "Burn subtitles" in Language swap, or run Caption on the dubbed clip, starting from a version without burned-in captions. You should see captions in the new language only.
8. Confirm the frame is 9:16, and use Reframe if it isn't. The preview should fill a vertical frame.
9. Export and watch the whole file once with sound on.

### Where lip sync has limits

The lip option re-animates one frame of the clip to the dubbed voice with Avatar IV. The head, face and hands move, while the clothes and background come from that frame.

It needs a clip of one person talking, up to 120 seconds. With two people talking, the one face in the frame speaks every line.

Lip re-sync does the same for any new audio, and [make a photo talk](/blog/make-a-photo-talk) covers the portrait version. For a reusable presenter, see [AI avatars and AI influencers](/ai-influencers).

### A worked length check

If you dub a 30 second clip, the budget is 75 words. A source script of 75 words whose translation needs 90 is 15 words over.

Cut the source script to about 65 words and record it again, with the hook line first. The translation then has room, and the dub fits without a rushed line.

### What a dub costs

A dub costs the sum of receipts for transcription, translation and speech, plus Avatar IV per second when you re-sync the lips. Looptake's [pricing](/pricing) states that a failed job costs nothing.

Each successful run pays its own receipts, so a re-run after a good result costs again. [Looptake's FAQ](/faq) says a failed job costs nothing.

### Research behind the length control

The same meaning takes a different number of words in another language, so translated speech rarely matches the source timing.

Federico et al. (IWSLT 2020) describe [a dubbing pipeline](https://arxiv.org/abs/2001.06785) with translation "generating output of preferred length" and prosodic alignment with the original speech.

### Test before you scale

Dub one clip into one language and post it as a separate upload, so the original keeps running for comparison.

[Make your first video](/app/sign-up) and run the test clip through Language swap.

## Common AI dubbing mistakes and how to avoid them

The most common AI dubbing mistakes are literal translation, old captions left on screen, cloning without consent, skipped platform labels, trusting lip sync claims and blind re-runs. Each has a fix you apply before you post.

1. A source script that fills the whole clip leaves the translation no room, so the dub rushes or loses the hook. Write the source under its word budget, and write a hook that does not depend on wordplay, using the [hook and retention principles](/viral-content-principles).
2. Old captions burned into the source compete with the new ones. Crop or remove them, then add target-language captions with Caption in the Lab. Play the clip once and confirm only one language is on screen.
3. Cloning first and asking later puts the project at risk. Get the speaker's consent in writing before you clone, and keep the file with the project.
4. Skipping the platform label. TikTok announced [labels for AI-generated content](https://newsroom.tiktok.com/en-us/new-labels-for-disclosing-ai-generated-content), YouTube Help has a page on [disclosing altered or synthetic content](https://support.google.com/youtube/answer/14328491), and Meta explains its [AI info labels](https://about.fb.com/news/2024/04/metas-approach-to-labeling-ai-generated-content-and-manipulated-media/). A cloned voice is synthetic audio, so read each page on the day you post, because wording and scope differ by platform and change over time.
5. Trusting a "perfect" lip sync claim. Scrub the clip on side angles and at cuts, where the mouth is hardest to match. If it looks off, switch to audio-only dubbing.
6. Re-running a finished job with the same script. Each finished run is billed, so the same script gives you the same problem and a second charge. Fix the script first.

## How to check that your dubbed video worked

A dubbed video has worked when the meaning, names, timing, on-screen text and captions all match the original in the target language, and your own analytics show viewers staying. Run steps 1 to 6 before you post and step 7 after the first post.

![Two women with headphones work at a laptop that shows a video call with one speaker.](https://cdn.looptake.com/media/blog/dub-a-video-and-keep-the-voice/inline-2.webp)

1. Listen to the dub, or ask a native speaker to listen. The meaning should match the original line by line, and the first sentence should still work as a hook.
2. Play each brand name, product name and number aloud, and fix the pronunciation or spelling with whatever the tool allows. Replay the line until the name sounds right.
3. Compare the dub's length with the original. The dub should end within the original clip length. If it runs over, cut words from the script.
4. Check the on-screen text. Every line should be in the target language and sit inside the 9:16 safe area, clear of the platform's buttons and caption bar.
5. Watch the clip once with sound off. The captions should be timed to the new audio and match the spoken words.
6. Confirm the speaker consented to the cloned voice, and set the AI label where the platform's current help page requires it.
7. After posting, open Publish, then Analytics, and compare retention and comments with the original clip. Dub into a second language only after the first dub holds retention and draws comments in the new language.

## Frequently asked questions

### What is AI dubbing, and how is it different from subtitles?

AI dubbing translates a video's speech into another language and generates a new voice track, often a clone of the original voice. Audio-only dubbing replaces the sound without touching the picture.

Wikipedia describes [dubbing](https://en.wikipedia.org/wiki/Dubbing_(filmmaking)) as a "post-production process", where new recordings replace the dialogue track. [Subtitles](https://en.wikipedia.org/wiki/Subtitles) add "texts representing the contents of the audio".

A [voice-over](https://en.wikipedia.org/wiki/Voice-over) is narration from outside the scene, read from a script.

### Can I clone my voice, or someone else's, to dub a video?

Clone your own voice, or get the speaker's consent in writing before cloning anyone else's, and keep that file. Rules on voice and likeness differ by country, so ask a lawyer before you clone a voice for anything beyond your own clips.

### Do I have to label an AI-dubbed video on TikTok, Instagram or YouTube?

Search each platform's help center for its AI-generated or altered content rule on the day you post, because the wording changes. A clip with a cloned voice carries synthetic audio, so set the label in the upload screen when the rule applies.

### How much does AI dubbing cost, and how many languages can I do at once?

[Looptake's pricing page](/pricing) says that a failed job costs nothing. One Language swap run takes 1 to 6 target languages, one clip each, according to the [Lab docs](/developers/docs/lab), so cost scales with the languages you pick.

### Is AI lip sync perfect?

Lip sync is not perfect. It works less well with side angles, covered mouths, hands over the face and fast cuts. Use a steady, front-facing shot of one person, and compare the result with the original clip before you post.

## Dub one clip first, then expand

Dub one clip before you dub a library, so a single test tells you whether AI dubbing works for your audience.

Today, pick one short clip, get the speaker's consent in writing if you plan to clone the voice, and write the word budget for the clip's length.

This week, run the clip through Language swap in the Lab into one language. Read the script against your budget, check names, on-screen text and captions, and post with any label the platform requires.

Once the dub has run, check its retention against the original. If it holds viewers, pick a second language and repeat the same steps.

[Make your first video](/app/sign-up) with Language swap and see how one dubbed clip performs.

## Sources

[From Speech-to-Speech Translation to Automatic Dubbing](https://arxiv.org/abs/2001.06785) · [Dubbing (filmmaking) - Wikipedia](https://en.wikipedia.org/wiki/Dubbing_(filmmaking)) · [Subtitles - Wikipedia](https://en.wikipedia.org/wiki/Subtitles)
