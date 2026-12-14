-- The one row a person may read outside the tenant they act in: their own membership, so the team
-- switch can list their teams.
--
-- A policy, not a `security definer` function: `team_members` must stay forced, and the predicate
-- names the acting user, so it can never return someone else's row (at worst it returns nothing).
--
-- The `looptake_current_team_id() is null` conjunct is the safety argument: permissive policies are
-- OR'd, and scoped reads such as `SELECT_MEMBERS` in `teams.rs` rely on the tenant policy alone.
-- Only `teams::members::for_user`, which sets `looptake.user_id` and no team, can reach this.
-- `select` only: no one may change their own membership from outside the team.
create policy team_members_own_rows on team_members
    for select
    using (
        looptake_current_team_id() is null
        and looptake_current_user_id() is not null
        and user_id = looptake_current_user_id()
    );

comment on policy team_members_own_rows on team_members is
    'Outside any tenant scope, a person may read the membership rows that name them and nothing '
    'else. The team-switch listing is the only caller; see 0042 for why this is a policy rather '
    'than a security definer function.';


-- Re-run the completeness assertion.
select looptake_assert_rls_complete();
