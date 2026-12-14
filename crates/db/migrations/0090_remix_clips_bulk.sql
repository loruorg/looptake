-- Viral remix, long video to clips, CSV bulk. All three are creations.

alter table creations add column kind text not null default 'prompt'
    constraint creations_kind_valid check (kind in ('prompt', 'remix', 'clip'));
-- Remix: the source link and what was read from it. Clip: the media to cut.
alter table creations add column source jsonb;
-- Rows made by one POST /videos/bulk.
alter table creations add column batch_id uuid;
-- Bulk rows that post when ready: { at, timezone, accounts, approval, sandbox, madeForKids }.
alter table creations add column schedule jsonb;

-- Clips may ask for up to 10; the others keep 4.
alter table creations drop constraint creations_count_valid;
alter table creations add constraint creations_count_valid
    check (count between 1 and 10 and (kind = 'clip' or count <= 4));

alter table creations drop constraint creations_stage_valid;
alter table creations add constraint creations_stage_valid
    check (stage in ('hook', 'script', 'visuals', 'voice', 'captions', 'music', 'render',
                     'ingest', 'transcribe', 'select', 'cut', 'done'));

create index creations_batch_idx on creations (batch_id, created_at) where batch_id is not null;

-- Clips are charged per started minute of source.
alter table credit_ledger drop constraint credit_ledger_spending_type_valid;
alter table credit_ledger add constraint credit_ledger_spending_type_valid
    check (spending_type is null or spending_type in ('image', 'premium_video', 'influencer_video_per_second', 'influencer_preview', 'studio_render', 'tts_per_15s', 'clip_minute'));
