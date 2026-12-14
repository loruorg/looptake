-- Refund stamp for the influencer preview render, which the worker refunds on failure like an
-- influencer video. The refund path stamps the object the ledger row names (`ref_kind =
-- 'influencer'`), so `GET /influencers/{id}` and `GET /credits` agree. A timestamp, so a double
-- refund shows as a conflict.
alter table influencers add column refunded_at timestamptz;

-- Partial: only the refund reconciliation reads it, and most rows are null.
create index influencers_refunded_idx on influencers (refunded_at) where refunded_at is not null;


-- Where the render went, so a reclaimed job polls instead of submitting (and paying) twice.
-- Same as `studio_renders` (0013); talking-head video is billed per second.
alter table influencers add column provider text;
alter table influencers add column provider_job_id text;
alter table influencer_videos add column provider text;
alter table influencer_videos add column provider_job_id text;

-- Unique, as with `studio_renders_provider_job_key`: a repeated callback resolves to one row.
create unique index influencers_provider_job_key on influencers (provider, provider_job_id)
    where provider_job_id is not null;
create unique index influencer_videos_provider_job_key
    on influencer_videos (provider, provider_job_id)
    where provider_job_id is not null;
