-- Roles become owner, admin, editor and client. `member` is renamed `editor`; `reviewer` and
-- `contributor` stay.
alter table team_members drop constraint team_members_role_valid;

update team_members set role = 'editor' where role = 'member';

alter table team_members alter column role set default 'editor';

alter table team_members add constraint team_members_role_valid
    check (role in ('owner', 'admin', 'editor', 'client', 'reviewer', 'contributor'));

-- The workspaces a member may reach. Null means every workspace.
alter table team_members add column workspace_ids uuid[];
