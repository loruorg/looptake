-- The held draft, and the status rename it needs.
--
-- `draft` used to mean an ASAP post (closest to publishing). It now means a post saved unfinished,
-- and existing `draft` rows become `queued`. The rewrite is exact: only `create_in` ever wrote
-- `draft`, for ASAP posts. The constraint is widened before the update so the old rows can move.
--
-- Publishers never pick up a `draft`: `posts::CLAIM_TARGET` refuses it, `posts::SELECT_DUE` reads
-- only `scheduled`, and `apps/api::jobs::publisher_is_owed` queues nothing for it. The default stays
-- 'draft', which now fails safe: an insert that forgot its status holds instead of publishing.

alter table posts drop constraint posts_status_valid;
alter table posts add constraint posts_status_valid
    check (status in ('draft', 'queued', 'scheduled', 'publishing', 'posted', 'partial', 'failed', 'cancelled'));

update posts set status = 'queued' where status = 'draft';


-- Same rewrite on target rows: `create_in` copies the post status onto targets, and
-- `posts::CLAIM_TARGET` compares against the stored target status. `partial` is absent, as in
-- `0014`: only a post can be partial.
alter table post_targets drop constraint post_targets_status_valid;
alter table post_targets add constraint post_targets_status_valid
    check (status in ('draft', 'queued', 'scheduled', 'publishing', 'posted', 'failed', 'cancelled'));

update post_targets set status = 'queued' where status = 'draft';


-- `posts_due_idx` stays partial on `status = 'scheduled'`: a held draft must not be swept, and a
-- `queued` post already has a live publisher from creation.
