-- The Lab's history: a liked mark and the last download on each take, and the indexes the
-- filters of `GET /lab/runs` read. Both columns sit under the row's tenant policy from `0095`.

alter table lab_items
    add column liked boolean not null default false,
    -- When the caller last downloaded a file of this take. Null when it never was.
    add column downloaded_at timestamptz,
    add constraint lab_items_marked_when_succeeded
        check (status = 'succeeded' or (not liked and downloaded_at is null));

-- `GET /lab/runs` lists one workspace, newest first, and pages by `(created_at, id)`.
create index lab_runs_workspace_idx on lab_runs (workspace_id, created_at desc, id desc);
-- The `liked`, `downloaded` and `model` filters ask whether a run has such an item.
create index lab_items_liked_idx on lab_items (run_id) where liked;
create index lab_items_downloaded_idx on lab_items (run_id) where downloaded_at is not null;
create index lab_items_model_idx on lab_items (model, run_id);

select looptake_assert_rls_complete();
