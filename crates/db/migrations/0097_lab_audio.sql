-- The Lab's audio runs: speech, voice change, music, dubbing and lip-sync. A run kind is no longer
-- always a model kind: voice change and dubbing chain a transcriber, a chat model and a speech model,
-- and lip-sync takes any model tagged for it.

alter table lab_runs drop constraint lab_runs_kind_valid;
alter table lab_runs add constraint lab_runs_kind_valid
    check (kind in ('video', 'edit', 'avatar', 'upscale', 'image', 'speech', 'voice', 'music', 'dub', 'lipsync'));

-- What one item asks beyond its run: the voice a speech model speaks in, or the language a dub
-- item speaks. `{}` for the kinds that need nothing more.
alter table lab_items add column params jsonb not null default '{}'::jsonb
    constraint lab_items_params_object check (jsonb_typeof(params) = 'object');
