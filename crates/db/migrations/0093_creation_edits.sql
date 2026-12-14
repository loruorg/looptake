-- Scene edits: a re-render of a finished video from the customer's own scenes.
alter table creations drop constraint creations_kind_valid;
alter table creations add constraint creations_kind_valid
    check (kind in ('prompt', 'remix', 'clip', 'edit'));
