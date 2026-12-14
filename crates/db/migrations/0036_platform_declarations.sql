-- Platform declarations made by the account holder: YouTube `made_for_kids` and TikTok
-- `brand_content_toggle` / `brand_organic_toggle`.
--
-- Stored on the row, like `posts.sandbox` (0035), because the publisher may run long after the
-- request. Nullable: null means "not stated", never `false`. `looptake_core::Declarations` is
-- three-valued, and `Platform::validate_declarations` refuses an unstated `made_for_kids` for
-- YouTube at request time.
--
-- Backfill: `made_for_kids = false` for existing rows, since that is what was always sent, so
-- scheduled posts still publish. The TikTok toggles were never sent, so they stay null.


-- ── the post's own declarations ──
alter table posts add column made_for_kids boolean;
alter table posts add column branded_content boolean;
alter table posts add column brand_organic boolean;

update posts set made_for_kids = false where made_for_kids is null;

comment on column posts.made_for_kids is
    'YouTube selfDeclaredMadeForKids, as the account holder stated it. Null means not stated, '
    'which apps/api refuses for a post that targets YouTube. False on every row that predates this '
    'column because false is the literal this build had already been sending for them.';

comment on column posts.branded_content is
    'TikTok brand_content_toggle: this video is a paid partnership promoting a third party. Null '
    'means not stated, and an unstated toggle is omitted from the wire rather than sent as false.';

comment on column posts.brand_organic is
    'TikTok brand_organic_toggle: this video promotes the creator''s own business. Null means not '
    'stated, handled exactly as branded_content is.';


-- ── the automation's, so a month of posts can carry one answer ──
--
-- Automation posts are created by the worker with no request body, so the automation states the
-- declarations once and each scheduled post copies them. Backfilled like posts.
alter table automations add column made_for_kids boolean;
alter table automations add column branded_content boolean;
alter table automations add column brand_organic boolean;

update automations set made_for_kids = false where made_for_kids is null;

comment on column automations.made_for_kids is
    'The audience declaration every post this automation schedules is created with. Same three '
    'valued meaning as posts.made_for_kids.';

comment on column automations.branded_content is
    'The paid-partnership disclosure every post this automation schedules is created with.';

comment on column automations.brand_organic is
    'The self-promotion disclosure every post this automation schedules is created with.';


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
