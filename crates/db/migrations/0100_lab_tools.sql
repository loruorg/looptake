-- The Lab's clip tools: captions burned into a clip, a clip remade with a character or a swapped
-- thing, and a face swap. A face swap run keeps the consent its caller gave in `params.consent`.

alter table lab_runs drop constraint lab_runs_kind_valid;
alter table lab_runs add constraint lab_runs_kind_valid
    check (kind in ('video', 'edit', 'avatar', 'upscale', 'image', 'speech', 'voice', 'music', 'dub', 'lipsync', 'caption', 'remix', 'faceswap'));

-- A face swap is refused without the caller's word that the face is theirs to use.
alter table lab_runs add constraint lab_runs_faceswap_consented
    check (kind <> 'faceswap' or coalesce(jsonb_typeof(params -> 'consent'), '') = 'object');

-- What a caption item heard: `{language?, lines: [{start, end, text, words?}]}`, so the caller can
-- edit the lines and burn them again. Null for every other item.
alter table lab_items add column transcript jsonb
    constraint lab_items_transcript_object check (transcript is null or jsonb_typeof(transcript) = 'object');
