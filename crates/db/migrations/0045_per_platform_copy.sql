-- Per-platform words (caption, tags, YouTube title) as nullable columns on `post_targets`.
--
-- On the target, because the fan-out is already one row per destination and the publisher claims
-- targets. Null means inherit the post's words; an empty string or array is a real value. No
-- backfill: `coalesce(target, post)` over null is the post's own caption. No post-level title: only
-- some platforms have one (`looptake_core::PublishingConstraints::max_title_units`).
alter table post_targets
    add column caption text,
    add column hashtags text[],
    add column title text;

-- A size backstop only. Real per-platform limits live in `crates/core/src/platform.rs` and are
-- checked at request time; this stops oversized text from other writers.
alter table post_targets
    add constraint post_targets_caption_bounded check (caption is null or length(caption) <= 20000),
    add constraint post_targets_title_bounded check (title is null or length(title) <= 1000);
