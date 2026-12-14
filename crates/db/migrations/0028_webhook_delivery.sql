-- Delivery history and the reason an endpoint was disabled.
--
-- `attempt_log` keeps every attempt (instant, status, latency, transport error), since the single
-- response columns from 0020 only hold the last one. `disabled_reason` explains `disabled_at`.
-- Both are additive with defaults.

-- One JSON object per attempt, oldest first, capped by the writer at
-- `looptake_db::webhooks::ATTEMPT_LOG_LIMIT`.
alter table webhook_deliveries
    add column attempt_log jsonb not null default '[]'::jsonb
        constraint webhook_deliveries_attempt_log_is_array check (jsonb_typeof(attempt_log) = 'array');

-- Why delivery stopped. Set in the same statement as `disabled_at`; null exactly when it is null.
alter table webhooks add column disabled_reason text;

-- The dispatcher's read: active endpoints for one team and event. Ordered by `created_at` so
-- delivery rows are created in a deterministic order.
create index webhooks_dispatch_idx on webhooks (team_id, created_at)
    where active and disabled_at is null;
