-- Every post goes out through ViceVox. The direct TikTok, Instagram and YouTube connections are
-- gone, and with them token refresh, granted scopes, first comments, publish modes and custom
-- thumbnails. A ViceVox key needs no refresh, so only the access-token column stays.
--
-- The token vault binds a key to new authenticated data, so no sealed key opens: every account
-- and every post target goes, and a post left with no target that has not finished is cancelled.
-- Production holds none of these rows, so this clears only dev data.
-- `social_accounts`, `post_targets` and `posts` force row-level security, so the owner writes with
-- it unforced inside this transaction, as in `0105`. `job_queue` does not force it.

delete from job_queue where kind = 'account.refresh';

-- Targets first: `post_targets.account_id` is `on delete restrict`.
alter table post_targets no force row level security;
delete from post_targets;
alter table post_targets force row level security;

alter table social_accounts no force row level security;
delete from social_accounts;
alter table social_accounts force row level security;

alter table posts no force row level security;
update posts set status = 'cancelled'
 where status in ('draft', 'queued', 'scheduled', 'publishing');
alter table posts force row level security;

-- Dropping a column drops the checks and indexes on it: `social_accounts_expiring_idx`,
-- `post_targets_publish_mode_known` and the three `post_targets_first_comment_*` checks.
alter table social_accounts
    drop constraint social_accounts_platform_valid,
    add constraint social_accounts_platform_valid check (platform in ('vicevox')),
    drop constraint social_accounts_vicevox_platform,
    alter column vicevox_platform set not null,
    drop column refresh_token_encrypted,
    drop column token_expires_at,
    drop column scopes,
    drop column thumbnails_refused_at;

alter table post_targets
    drop constraint post_targets_platform_valid,
    add constraint post_targets_platform_valid check (platform in ('vicevox')),
    drop column first_comment,
    drop column first_comment_attempted_at,
    drop column first_comment_id,
    drop column first_comment_error,
    drop column publish_mode;

alter table automations drop column tiktok_mode;
