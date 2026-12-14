-- The Lab's lip re-sync: one frame of a clip lip-synced to new speech. A re-sync item records the
-- frame it animated in `params` (`frameSeconds`, `frameUrl`). A lip-sync, a re-sync or a dub that
-- re-syncs lips notes what it made before its model job there too, so a retry that polls the job
-- does not pay for the speech again.

alter table lab_runs drop constraint lab_runs_kind_valid;
alter table lab_runs add constraint lab_runs_kind_valid
    check (kind in ('video', 'edit', 'avatar', 'upscale', 'image', 'speech', 'voice', 'music', 'dub', 'lipsync', 'caption', 'remix', 'faceswap', 'trim', 'reframe', 'sound', 'speed', 'grade', 'join', 'cutout', 'relight', 'expand', 'resync'));
