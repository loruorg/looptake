-- The Lab's clip tools (trim, reframe, sound, speed, grade, join), which run only ffmpeg on our
-- workers, and its image tools (cutout, relight, expand), which run on image models. A clip tool
-- item names `looptake/ffmpeg` as its model and is quoted and charged 0.

alter table lab_runs drop constraint lab_runs_kind_valid;
alter table lab_runs add constraint lab_runs_kind_valid
    check (kind in ('video', 'edit', 'avatar', 'upscale', 'image', 'speech', 'voice', 'music', 'dub', 'lipsync', 'caption', 'remix', 'faceswap', 'trim', 'reframe', 'sound', 'speed', 'grade', 'join', 'cutout', 'relight', 'expand'));
