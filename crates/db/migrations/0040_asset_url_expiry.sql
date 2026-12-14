-- When an asset's URL stops working, for URLs we minted.
--
-- A customer's own URL and a CDN URL never expire; a presigned GET we minted lasts up to
-- `looptake_storage::Ttl::MAX`. The row records which, so the listing re-signs only expired ones.
-- Null means "never expires" (all rows written before this column hold customer URLs). Not derived
-- from `updated_at`, which a rename moves.
alter table assets
    add column url_expires_at timestamptz;

-- The refresh predicate is `storage_key is not null and url_expires_at <= now()`, evaluated on a page
-- `assets_workspace_kind_idx` has already chosen, so no index here.
comment on column assets.url_expires_at is
    'When `url` stops working. Null for a URL we did not mint -- the customer''s own address, or a '
    'CDN URL over our bucket. Set by the ingest and rewritten by the read path when it re-signs.';
