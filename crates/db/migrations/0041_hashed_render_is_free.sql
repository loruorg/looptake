-- A content row with a cache key carries no charge.
--
-- Every path that writes `content_hash` is a deck (Turbo) render priced at zero; Studio rows, which
-- charge, have no deck and no hash. This makes that a property of the column, so a future charging
-- writer fails at INSERT instead of letting `find_by_hash` serve paid work. It also covers
-- `content::set_deck`, which recomputes the hash without reading `credits_spent`.
-- `crates/db/src/content.rs` asserts the constraint text.
alter table content
    add constraint content_hashed_render_is_free
    check (content_hash is null or credits_spent = 0);

comment on constraint content_hashed_render_is_free on content is
    'A row with a cache key has spent nothing, so `db::content::find_by_hash` can only ever serve a '
    'render that was free to make. Written because the argument for leaving that cache unwired '
    'rests on it and nothing enforced it.';
