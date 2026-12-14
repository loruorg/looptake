-- How far a publish goes (`publish`, `draft`, `inbox`), as one column replacing `send_to_inbox`.
--
-- One column makes contradictory states unstorable. The CHECK matches `PublishMode::as_str`, so a bad
-- value fails at write time rather than when the row is loaded. Backfill: `true` was inbox, `false`
-- was publish; no existing row becomes a draft.
alter table post_targets
    add column publish_mode text not null default 'publish'
        constraint post_targets_publish_mode_known
        check (publish_mode in ('publish', 'draft', 'inbox'));

update post_targets set publish_mode = 'inbox' where send_to_inbox;

-- Dropped, so no second column can disagree with it.
alter table post_targets drop column send_to_inbox;
