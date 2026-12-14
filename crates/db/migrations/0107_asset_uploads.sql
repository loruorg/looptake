-- The library grows up: where each asset came from, a liked mark, and the Lab's outputs.
--
-- `source` is `upload` (a file sent through `POST /uploads`), `lab` (an output of a Lab item) or
-- `import` (added by URL, which every earlier row was). A Lab output names its item and its place
-- in `lab_items.outputs`, so the copy below runs once per output and a deleted asset stays deleted.

alter table assets
    add column source text not null default 'import'
        constraint assets_source_valid check (source in ('upload', 'lab', 'import')),
    add column liked boolean not null default false,
    add column lab_item_id uuid references lab_items (id) on delete cascade,
    add column lab_output integer
        constraint assets_lab_output_non_negative check (lab_output is null or lab_output >= 0),
    -- A Lab asset always names its item and output, and nothing else names one.
    add constraint assets_lab_origin
        check ((source = 'lab') = (lab_item_id is not null and lab_output is not null)
               and (lab_item_id is null) = (lab_output is null));

-- One asset per Lab output. Also the index the cascade from `lab_items` uses.
create unique index assets_lab_output_idx on assets (lab_item_id, lab_output)
    where lab_item_id is not null;
-- The `liked` filter of `GET /assets`.
create index assets_liked_idx on assets (workspace_id, created_at desc) where liked;


-- Copy one succeeded item's outputs into the library: `[{url, kind, width?, height?, seconds?}]`.
--
-- Runs as the caller, so the insert passes the tenant policy for the item's own team. Outputs with
-- no URL or a kind the library has no word for are skipped. `storage_key` stays null: the object
-- belongs to the Lab item, and deleting the asset must not delete it.
create or replace function looptake_copy_lab_outputs(p_item uuid) returns void
    language sql
as $$
    insert into assets (id, team_id, workspace_id, kind, name, url, width, height, duration_ms,
                        source, lab_item_id, lab_output, created_at)
    select gen_random_uuid(),
           i.team_id,
           r.workspace_id,
           o.value->>'kind',
           left(regexp_replace(btrim(r.prompt), '\s+', ' ', 'g'), 120),
           o.value->>'url',
           case when jsonb_typeof(o.value->'width') = 'number'
                then (o.value->>'width')::numeric::integer end,
           case when jsonb_typeof(o.value->'height') = 'number'
                then (o.value->>'height')::numeric::integer end,
           case when jsonb_typeof(o.value->'seconds') = 'number'
                then ((o.value->>'seconds')::numeric * 1000)::integer end,
           'lab',
           i.id,
           (o.ordinality - 1)::integer,
           coalesce(i.finished_at, i.updated_at)
      from lab_items i
      join lab_runs r on r.id = i.run_id
     cross join lateral jsonb_array_elements(i.outputs) with ordinality as o (value, ordinality)
     where i.id = p_item
       and i.status = 'succeeded'
       and jsonb_typeof(o.value->'url') = 'string'
       and o.value->>'kind' in ('image', 'video', 'audio')
    on conflict (lab_item_id, lab_output) where lab_item_id is not null do nothing
$$;

create or replace function looptake_lab_outputs_to_assets() returns trigger
    language plpgsql
as $$
begin
    perform looptake_copy_lab_outputs(new.id);
    return null;
end
$$;

revoke all on function looptake_copy_lab_outputs(uuid) from public;
revoke all on function looptake_lab_outputs_to_assets() from public;
-- The trigger calls it as whoever finished the item: the worker, under `looptake_app`.
grant execute on function looptake_copy_lab_outputs(uuid) to looptake_app;

-- Once, on the move to `succeeded`. Later writes to the item (a refund mark) do not copy again.
create trigger lab_items_outputs_to_assets
    after update of status on lab_items
    for each row
    when (new.status = 'succeeded' and old.status is distinct from 'succeeded')
    execute function looptake_lab_outputs_to_assets();


-- The outputs that already exist. All three tables force RLS, so the owner reads and writes them
-- unforced inside this transaction.
alter table assets no force row level security;
alter table lab_items no force row level security;
alter table lab_runs no force row level security;

select looptake_copy_lab_outputs(id) from lab_items where status = 'succeeded';

alter table assets force row level security;
alter table lab_items force row level security;
alter table lab_runs force row level security;

select looptake_assert_functions_locked_down();
