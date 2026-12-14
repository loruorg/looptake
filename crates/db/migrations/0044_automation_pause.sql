-- Hold a launched automation without throwing its calendar away, and give it back unbroken.
--
-- `POST /automations/{id}/cancel` was the only way to stop a run, and it cancels every post the run
-- scheduled: a customer who wanted a week off lost the month.
--
-- # What pause does to work that is already queued, and why
--
-- **It holds it. It does not drop it, and the resume does not re-queue it.** Two things this schema
-- already says force that, and getting it wrong is the defect `0019`'s `job_queue_dedupe_key`
-- produces:
--
--   * There is no way to drop a queued job and there should not be. `0025` grants the application
--     role `select` on `job_queue` and nothing else; every write is a named function, and a
--     "delete a pending job" function would hand a request handler the ability to lose work a
--     worker may be about to do. `0043`'s header makes the same argument about `update`.
--   * A resume that re-queued would be swallowed. `job_queue_dedupe_key` is unique over
--     `status in ('pending', 'running')` and `looptake_enqueue_job` ends `on conflict do nothing`,
--     handing the caller back the **existing** job's id, which reads at the call site as a
--     successful enqueue. Every held post whose publisher is still pending would keep its
--     original `run_at`, so a month held for a week would fire at the instants the customer
--     paused to avoid.
--
-- So the queued publisher is left exactly where it is, and three readers are taught the hold:
-- `posts::SELECT_DUE` stops calling a paused run's post due, `posts::CLAIM_TARGET` refuses the
-- claim that would send it, and `apps/worker/src/jobs/publish.rs` refuses earlier and more
-- legibly. The resume then **moves** the jobs it already has —
-- [`looptake_rearm_automation_publishers`] below — and enqueues only for the posts that hold no
-- live key, which is exactly the set whose publisher already ran and skipped during the hold.
-- The partition is decided by the unique index and by `status = 'pending'`, not by a read the
-- caller takes and then acts on, so there is no window in which a post gets two publishers or
-- none.
--
-- # Why `paused_at` and not a `paused` boolean
--
-- The resume has to know how long the hold lasted, because that is what it shifts the remaining
-- calendar by: a run held for a week resumes with its remaining posts a week later, in the same
-- rhythm, rather than firing the held days all at once the moment somebody presses resume. A
-- boolean cannot answer "how long", and a second timestamp column beside a boolean would be two
-- representations of one fact.

alter table automations add column paused_at timestamptz;


-- `paused` joins the six states `0015` wrote. `looptake_core::AutomationStatus` is the machine and
-- this is the column's own copy of its vocabulary — the two are compared by
-- `crates/db`'s `the_status_check_lists_exactly_the_state_machines_states`.
alter table automations drop constraint automations_status_valid;
alter table automations add constraint automations_status_valid
    check (status in ('draft', 'generating', 'review', 'launched', 'paused', 'cancelled', 'completed'));

-- `paused_at` is set exactly while the run is paused.
--
-- A constraint rather than a convention, because the resume divides by it: it computes the shift
-- as `now() - paused_at`, and a paused row with a null `paused_at` would either shift by nothing
-- (the held week fires at once) or fail a request the customer cannot get past. Written as an
-- equality between two booleans so it fails in **both** directions — a row that leaves `paused`
-- carrying a stale timestamp is as refused as one that enters it without one, which is what makes
-- `paused_at is not null` a safe reading of "held right now" for anything that asks.
alter table automations add constraint automations_paused_at_matches_status
    check ((status = 'paused') = (paused_at is not null));

-- The two partial indexes `0015` created are already right about a paused run and are named here
-- because "already right" is a claim somebody should be able to check:
--
--   * `automations_one_live_per_name` is partial on `status not in ('cancelled', 'completed')`,
--     so a paused run keeps its name reserved. A customer cannot create a second "Summer launch"
--     while the first one is merely held.
--   * `automations_launched_idx` and `automations::SELECT_FINISHED` are partial on
--     `status = 'launched'`, so the completion sweep stops looking at a paused run. Without that,
--     a run held past its horizon would be completed — and `completed` is terminal, so the held
--     calendar would be unresumable for ever.


-- Move every **pending** publisher this automation owns onto its post's own instant.
--
-- # Why this exists beside `looptake_reschedule_job` rather than being a loop over it
--
-- `0043` moves one job by key, which is what `POST /posts/{id}/reschedule` needs. A resume moves
-- a whole calendar: a month at two posts a day is sixty round trips inside one request, and the
-- transaction that holds them is the one a customer is waiting on. This is the same write over a
-- set, and it takes its new `run_at` **from the post row** rather than from a parameter, which is
-- the property that matters: `posts.scheduled_time` has already been shifted by the caller when
-- this runs, so the queue is being made to agree with the row instead of with a number the caller
-- computed twice.
--
-- # What it will not do, in the same words `0043` uses
--
--   * **`status = 'pending'` only.** A `running` job is one a worker holds and its `run_at` no
--     longer schedules anything. That publisher re-reads `posts.scheduled_time` before it sends,
--     finds the post in the future, and skips — releasing the key, after which the reconcile
--     sweep queues it when it is really due. That is the backstop, and it is the whole of the
--     answer for the window this refuses.
--   * **The tenancy check `looptake_enqueue_job` makes, in the same words.** `security definer`
--     means the queue's own policy does not filter this, so a handler scoped to team A must not
--     move team B's jobs by naming their automation. A null scope is the worker or a migration,
--     and neither reaches this.
--   * **`run_at` is the only assignment.** No status, no lease, no counter, no payload — which is
--     what makes "un-leasing a running job" unreachable rather than merely unintended.
--   * **It builds no dedupe key.** The prefix is a parameter, passed by the one Rust function that
--     spells `post.publish:` (`apps/api::jobs::post_publish_key`), because a second spelling of
--     that key is two live publishers for one post and `0019`'s index cannot see that they are the
--     same work. `apps/api`'s `the_publish_key_is_the_one_the_worker_writes` already guards the
--     seam between the two binaries; this stays out of it by never holding the string.
--
-- Returns the post ids whose publisher was moved, so the caller can tell those apart from the
-- posts that hold no live key and need one queued. Returning the set rather than a count is the
-- point: the caller enqueues for the difference, and the difference is what "exactly once" means
-- here.
create or replace function looptake_rearm_automation_publishers(
    p_team_id uuid,
    p_automation_id uuid,
    p_key_prefix text
) returns setof uuid
    language plpgsql
    security definer
    set search_path = pg_catalog, public
as $$
declare
    v_scope uuid := looptake_current_team_id();
begin
    if v_scope is not null and p_team_id is distinct from v_scope then
        raise exception 'job team % does not match the transaction scope %', p_team_id, v_scope
            using errcode = 'insufficient_privilege';
    end if;
    if p_key_prefix is null or length(p_key_prefix) = 0 then
        raise exception 'a publish key prefix is required to re-arm an automation'
            using errcode = 'invalid_parameter_value';
    end if;

    return query
    update job_queue j
       set run_at = p.scheduled_time
      from posts p
     where j.dedupe_key = p_key_prefix || p.id::text
       and j.status = 'pending'
       and j.team_id = p_team_id
       -- Spelled out rather than left to the policy, which is the rule for a `security definer`
       -- function and the opposite of the rule for an ordinary statement: `posts` has *forced*
       -- row-level security and this function is the deliberate exception to it, so the tenancy
       -- has to be in the `where` where a reviewer can see it. `0019`'s `looptake_enqueue_job` and
       -- `0043`'s `looptake_reschedule_job` both do the same.
       and p.team_id = p_team_id
       and p.automation_id = p_automation_id
       and p.status = 'scheduled'
       and p.scheduled_time is not null
    returning p.id;
end
$$;

-- The API role, and only the API role, exactly as `0043` grants its own. The worker has no reason
-- to move a whole automation's publishers: a consumer that could would be rescheduling a calendar
-- without any post's own column having changed.
revoke all on function looptake_rearm_automation_publishers(uuid, uuid, text) from public;
grant execute on function looptake_rearm_automation_publishers(uuid, uuid, text) to looptake_app;

comment on function looptake_rearm_automation_publishers(uuid, uuid, text) is
    'Moves every pending publisher of one automation onto its post''s scheduled_time, for '
    'POST /automations/{id}/resume. Writes no other column and refuses a running job, because the '
    'lease is the worker''s.';
