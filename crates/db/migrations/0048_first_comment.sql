-- The first comment: what to post under a live post, and what happened when we tried.
-- `firstComment` was previously refused at `POST /posts`, so no stored data has another meaning.
--
-- On `post_targets`, like `0045`: support is per platform
-- (`looptake_core::PublishingConstraints::supports_first_comment`); TikTok has no comment API.
-- Null means no comment; empty or whitespace input is treated as unwritten.
--
-- The comment is a second call after publish and can fail alone (see
-- `apps/worker/src/jobs/publish.rs`). Outcome columns:
--
--   * `first_comment_attempted_at`: set by compare-and-set BEFORE the call. A retry that finds it
--     set never sends again, so a reclaimed job cannot post a duplicate comment.
--   * `first_comment_id`: the platform's comment id, when the call returned one.
--   * `first_comment_error`: why it failed, shown on `GET /posts/{id}`.
--
-- The state is derived from these by `looptake_db::posts::FirstCommentState`, not stored, so
-- "attempted, no outcome" (a crashed attempt) needs no extra write.
alter table post_targets
    add column first_comment text,
    add column first_comment_attempted_at timestamptz,
    add column first_comment_id text,
    add column first_comment_error text;

-- Size backstop, like `0045`'s. Real limits are per platform in `crates/core/src/platform.rs`,
-- checked at request time and in the publisher's pre-flight. 20000 matches
-- `post_targets_caption_bounded`, so platform limit changes need no migration.
alter table post_targets
    add constraint post_targets_first_comment_bounded
        check (first_comment is null or length(first_comment) <= 20000);

-- An id and an error are mutually exclusive. `FirstCommentState` reads the id first, so a row with
-- both would hide the error.
alter table post_targets
    add constraint post_targets_first_comment_outcome_exclusive
        check (first_comment_id is null or first_comment_error is null);

-- Neither outcome may exist without the attempt stamp: an outcome without it means a writer skipped
-- the duplicate-comment guard.
alter table post_targets
    add constraint post_targets_first_comment_outcome_needs_an_attempt
        check (first_comment_attempted_at is not null
               or (first_comment_id is null and first_comment_error is null));
