-- AI-content declarations: TikTok `post_info.is_aigc` and YouTube `status.containsSyntheticMedia`.
-- Instagram's Graph API has no such field.
--
-- Two columns, because the platforms ask two differently worded questions (see
-- `looptake_core::Declarations`). Nullable with no backfill: nothing was ever sent, so null is the
-- true record. Neither platform requires the key, so a null omits it and existing posts publish
-- unchanged. Stored on the row, as in 0035/0036, because the publisher may run after the request.
-- No new table, so no new policy.


-- ── the post's own statements ──
alter table posts add column ai_generated boolean;
alter table posts add column contains_synthetic_media boolean;

comment on column posts.ai_generated is
    'TikTok post_info.is_aigc: this video is AI-generated content, as the account holder stated '
    'it. Null means not stated and omits the key from the wire, which is what every row predating '
    'this column does — nothing was ever sent, so there is nothing to record.';

comment on column posts.contains_synthetic_media is
    'YouTube status.containsSyntheticMedia: this video contains synthetic or altered media. Null '
    'means not stated, handled exactly as ai_generated is. A separate column because TikTok and '
    'YouTube ask differently worded questions and one answer cannot be sent to both.';


-- ── the automation's, so a month of posts can carry one answer ──
--
-- Automation posts are created by the worker with no request body, so the automation states this
-- once and each slot copies it. Not backfilled.
alter table automations add column ai_generated boolean;
alter table automations add column contains_synthetic_media boolean;

comment on column automations.ai_generated is
    'The AI-generated declaration every post this automation schedules is created with. Same three '
    'valued meaning as posts.ai_generated.';

comment on column automations.contains_synthetic_media is
    'The synthetic-media declaration every post this automation schedules is created with.';


-- ── the policies these columns inherited, asserted ──
do $$
begin
    if not exists (
        select 1 from pg_tables where tablename = 'posts' and rowsecurity
    ) then
        raise exception 'posts lost row level security; the columns added here would be readable across tenants';
    end if;
    if not exists (
        select 1 from pg_tables where tablename = 'automations' and rowsecurity
    ) then
        raise exception 'automations lost row level security; the columns added here would be readable across tenants';
    end if;
end
$$;
