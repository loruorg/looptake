/**
 * The team: its name, who is in it, who is invited, and what each person can reach.
 *
 * Membership lives on `/api/session`, not `/api/v1`: a leaked key must never be able to invite
 * people or change roles.
 *
 *  - **A role change is drafted, then saved.** A native select fires `change` for each option a
 *    keyboard walks past, so the select only moves a draft and a button beside it writes.
 *  - **A control that cannot work is not drawn.** The last owner gets text and a reason, not a
 *    disabled select. Non-admins see the team without the admin controls.
 */
import { useMemo, useRef, useState } from 'react';
import type { FormEvent } from 'react';
import { API_V1, ApiError, SESSION_API, apiRequest } from '../../lib/api';
import Confirm from './Confirm';
import { Empty, Failed, Loading } from './ScreenState';
import { useLoad } from './useLoad';
import { bool, list, num, rows, str, strings } from './parse';
import { agoLabel, dateLabel, initials } from './format';

type RoleId = 'owner' | 'admin' | 'editor' | 'client' | 'reviewer' | 'contributor';

/** The roles, most authority first, with the one line that tells each apart. */
const ROLES: readonly { readonly id: RoleId; readonly name: string; readonly grants: string }[] = [
  { id: 'owner', name: 'Owner', grants: 'Everything, including billing, API keys and owners.' },
  { id: 'admin', name: 'Admin', grants: 'Everything except billing and API keys. Manages people.' },
  { id: 'editor', name: 'Editor', grants: 'Create and edit content. No billing or team.' },
  {
    id: 'client',
    name: 'Client',
    grants: 'Assigned workspaces only. View, approve, reject and comment.',
  },
  { id: 'reviewer', name: 'Reviewer', grants: 'Approve, reject and comment. Cannot create or publish.' },
  {
    id: 'contributor',
    name: 'Contributor',
    grants: 'Create content. Everything they make waits for approval.',
  },
];

/** `member` is the old name for editor; the API can still send it. */
function normalRole(id: string): string {
  return id === 'member' ? 'editor' : id;
}

function roleName(id: string): string {
  const role = normalRole(id);
  return ROLES.find((entry) => entry.id === role)?.name ?? id;
}

function roleGrants(id: string): string | null {
  const role = normalRole(id);
  return ROLES.find((entry) => entry.id === role)?.grants ?? null;
}

/** The pastel each role is drawn in: a second channel beside the role's name, never instead of it. */
const ROLE_TONE: Readonly<Record<string, string>> = {
  owner: 'lavender',
  admin: 'sky',
  editor: 'mint',
  client: 'peach',
  reviewer: 'butter',
  contributor: 'rose',
};

const MARK_TONES = ['lavender', 'sky', 'mint', 'peach', 'butter', 'rose'] as const;

/** A steady pastel for a monogram, so the same person keeps the same colour on every visit. */
function markTone(key: string): string {
  let sum = 0;
  for (const char of key) sum = (sum + char.charCodeAt(0)) % 997;
  return MARK_TONES[sum % MARK_TONES.length];
}

function isAdmin(role: string | null): boolean {
  return role === 'owner' || role === 'admin';
}

/** The roles this person may hand out. Only an owner makes an owner. */
function grantable(yourRole: string | null): typeof ROLES {
  return yourRole === 'owner' ? ROLES : ROLES.filter((role) => role.id !== 'owner');
}

interface Member {
  readonly id: string;
  readonly email: string;
  readonly name: string | null;
  readonly role: string;
  /** Null means every workspace. */
  readonly workspaceIds: readonly string[] | null;
  readonly lastActiveAt: string | null;
  /** `active`, `invited` or `deleted`. */
  readonly status: string;
}

interface Seats {
  readonly used: number;
  /** Null when there is no seat limit. */
  readonly limit: number | null;
}

interface Membership {
  readonly id: string;
  readonly name: string;
  readonly role: string;
  readonly status: string;
  readonly current: boolean;
}

interface Team {
  readonly id: string;
  readonly name: string;
  readonly youId: string | null;
  readonly yourRole: string | null;
  readonly seats: Seats | null;
  readonly members: readonly Member[];
}

interface Invite {
  readonly id: string;
  readonly email: string;
  readonly role: string;
  readonly workspaceIds: readonly string[] | null;
  readonly expiresAt: string | null;
  readonly expired: boolean;
  readonly lastSentAt: string | null;
}

interface Workspace {
  readonly id: string;
  readonly name: string;
}

function scopeOf(source: unknown): readonly string[] | null {
  return Array.isArray((source as Record<string, unknown> | null)?.workspaceIds)
    ? strings(source, 'workspaceIds')
    : null;
}

function seatsOf(source: unknown): Seats | null {
  const seats = (source as Record<string, unknown> | null)?.seats;
  if (typeof seats !== 'object' || seats === null) return null;
  const limit = (seats as Record<string, unknown>).limit;
  return { used: num(seats, 'used'), limit: typeof limit === 'number' ? limit : null };
}

function toMemberships(data: unknown): readonly Membership[] {
  const out: Membership[] = [];
  for (const item of list(data, 'teams')) {
    const id = str(item, 'id');
    const name = str(item, 'name');
    if (id === null || name === null) continue;
    out.push({
      id,
      name,
      role: str(item, 'role') ?? 'editor',
      status: str(item, 'status') ?? 'active',
      current: bool(item, 'current'),
    });
  }
  return out;
}

function toTeam(data: unknown): Team {
  const members: Member[] = [];
  for (const item of list(data, 'members')) {
    const id = str(item, 'id');
    const email = str(item, 'email');
    if (id === null || email === null) continue;
    members.push({
      id,
      email,
      name: str(item, 'name'),
      role: str(item, 'role') ?? 'editor',
      workspaceIds: scopeOf(item),
      lastActiveAt: str(item, 'lastActiveAt'),
      status: str(item, 'status') ?? 'active',
    });
  }
  return {
    id: str(data, 'id') ?? '',
    name: str(data, 'name') ?? 'Your team',
    youId: str(data, 'youId'),
    yourRole: str(data, 'yourRole'),
    seats: seatsOf(data),
    members,
  };
}

function toInvites(data: unknown): { readonly invites: readonly Invite[]; readonly seats: Seats | null } {
  const invites: Invite[] = [];
  for (const item of list(data, 'invites')) {
    const id = str(item, 'id');
    const email = str(item, 'email');
    if (id === null || email === null) continue;
    invites.push({
      id,
      email,
      role: str(item, 'role') ?? 'editor',
      workspaceIds: scopeOf(item),
      expiresAt: str(item, 'expiresAt'),
      expired: bool(item, 'expired'),
      lastSentAt: str(item, 'lastSentAt'),
    });
  }
  return { invites, seats: seatsOf(data) };
}

function toWorkspaces(data: unknown): readonly Workspace[] {
  const out: Workspace[] = [];
  for (const item of rows(data)) {
    const id = str(item, 'id');
    if (id === null || str(item, 'archivedAt') !== null) continue;
    out.push({ id, name: str(item, 'name') ?? id });
  }
  return out;
}

function seatsLabel(seats: Seats): string {
  return seats.limit === null
    ? `${seats.used} ${seats.used === 1 ? 'seat' : 'seats'}`
    : `${seats.used} of ${seats.limit} seats`;
}

function scopeLabel(ids: readonly string[] | null, workspaces: readonly Workspace[]): string {
  if (ids === null) return 'All workspaces';
  if (ids.length === 0) return 'No workspaces';
  const names = ids.map((id) => workspaces.find((w) => w.id === id)?.name ?? null);
  if (names.every((name) => name !== null) && ids.length <= 2) return names.join(', ');
  return `${ids.length} ${ids.length === 1 ? 'workspace' : 'workspaces'}`;
}

/** The invite failures worth their own sentence. */
function inviteError(cause: unknown): string | null {
  if (!(cause instanceof ApiError)) return null;
  if (cause.type === 'conflict') return 'That person is already a member or has an open invite.';
  if (cause.type === 'usage_limit_reached') {
    return 'Every seat is in use. Remove someone or revoke an invite.';
  }
  return null;
}

// ─────────────────────────────── workspace scope ───────────────────────────────

interface ScopeProps {
  readonly id: string;
  readonly value: readonly string[] | null;
  readonly workspaces: readonly Workspace[] | null;
  readonly onChange: (value: readonly string[] | null) => void;
}

/** "All workspaces", or a checkbox list of the ones this person can reach. */
function WorkspaceScope({ id, value, workspaces, onChange }: ScopeProps) {
  const all = value === null;
  return (
    <fieldset className="lt-field lt-scope">
      <legend>Workspaces</legend>
      <label className="lt-choice">
        <input type="radio" name={`${id}-scope`} checked={all} onChange={() => onChange(null)} />
        <span>All workspaces, including new ones</span>
      </label>
      <label className="lt-choice">
        <input
          type="radio"
          name={`${id}-scope`}
          checked={!all}
          onChange={() => onChange(value ?? [])}
        />
        <span>Only the ones I pick</span>
      </label>
      {!all &&
        (workspaces === null ? (
          <p className="lt-field-hint lt-faint">Loading workspaces</p>
        ) : (
          <div className="lt-scope-list">
            {workspaces.map((workspace) => (
              <label className="lt-choice" key={workspace.id}>
                <input
                  type="checkbox"
                  checked={value.includes(workspace.id)}
                  onChange={(event) =>
                    onChange(
                      event.target.checked
                        ? [...value, workspace.id]
                        : value.filter((entry) => entry !== workspace.id),
                    )
                  }
                />
                <span>{workspace.name}</span>
              </label>
            ))}
          </div>
        ))}
    </fieldset>
  );
}

// ─────────────────────────────── the screen ───────────────────────────────

export default function TeamSettings() {
  const state = useLoad<Team>(
    (signal) => apiRequest<unknown>('GET', `${SESSION_API}/team`, { signal }).then(toTeam),
    [],
  );
  const team = state.data;
  const admin = isAdmin(team?.yourRole ?? null);

  // Admin only; the API answers 403 to everyone else, so it is not asked.
  const invites = useLoad<ReturnType<typeof toInvites> | null>(
    (signal) =>
      admin
        ? apiRequest<unknown>('GET', `${SESSION_API}/team/invites`, { signal }).then(toInvites)
        : Promise.resolve(null),
    [admin],
  );

  const workspaces = useLoad<readonly Workspace[]>(
    (signal) => apiRequest<unknown>('GET', `${API_V1}/workspaces`, { signal }).then(toWorkspaces),
    [],
  );

  const teams = useLoad<readonly Membership[]>(
    (signal) => apiRequest<unknown>('GET', `${SESSION_API}/teams`, { signal }).then(toMemberships),
    [],
  );
  const [switching, setSwitching] = useState<string | null>(null);
  const [switchError, setSwitchError] = useState<unknown>(null);

  const [nameDraft, setNameDraft] = useState<string | null>(null);
  const [savingName, setSavingName] = useState(false);
  const [nameError, setNameError] = useState<unknown>(null);

  const [inviteEmail, setInviteEmail] = useState('');
  const [inviteRole, setInviteRole] = useState<RoleId>('editor');
  const [inviteScope, setInviteScope] = useState<readonly string[] | null>(null);
  const [inviting, setInviting] = useState(false);
  const [inviteFailure, setInviteFailure] = useState<unknown>(null);
  // An instance that sends no mail answers with the invite link for the admin to pass on.
  const [inviteLink, setInviteLink] = useState<{ email: string; link: string } | null>(null);

  const [inviteBusy, setInviteBusy] = useState<string | null>(null);
  const [inviteRowError, setInviteRowError] = useState<{ id: string; cause: unknown } | null>(null);
  const [pendingRevoke, setPendingRevoke] = useState<Invite | null>(null);
  const [revoking, setRevoking] = useState(false);
  const [revokeError, setRevokeError] = useState<unknown>(null);

  const [roleDrafts, setRoleDrafts] = useState<Record<string, string>>({});
  const [roleBusy, setRoleBusy] = useState<string | null>(null);
  const [roleError, setRoleError] = useState<{ id: string; cause: unknown } | null>(null);

  // The member whose access is open for editing, and the draft scope.
  const [accessFor, setAccessFor] = useState<string | null>(null);
  const [accessDraft, setAccessDraft] = useState<readonly string[] | null>(null);
  const [accessBusy, setAccessBusy] = useState(false);
  const [accessError, setAccessError] = useState<unknown>(null);

  const [pendingRemoval, setPendingRemoval] = useState<Member | null>(null);
  const [removing, setRemoving] = useState(false);
  const [removeError, setRemoveError] = useState<unknown>(null);

  const [announcement, setAnnouncement] = useState<string | null>(null);
  const membersHeading = useRef<HTMLHeadingElement>(null);
  const invitesHeading = useRef<HTMLHeadingElement>(null);

  const nameValue = nameDraft ?? team?.name ?? '';
  const nameDirty = team !== null && nameDraft !== null && nameDraft.trim() !== team.name;

  const owners = useMemo(
    () => (team?.members ?? []).filter((member) => member.role === 'owner').length,
    [team],
  );

  const seats = invites.data?.seats ?? team?.seats ?? null;
  const roles = grantable(team?.yourRole ?? null);
  const workspaceList = workspaces.data ?? [];

  async function saveName(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!nameDirty || savingName) return;
    setSavingName(true);
    setNameError(null);
    try {
      await apiRequest('PATCH', `${SESSION_API}/team`, { body: { name: nameValue.trim() } });
      setAnnouncement(`The team is now called ${nameValue.trim()}.`);
      setNameDraft(null);
      state.reload();
    } catch (cause) {
      setNameError(cause);
    } finally {
      setSavingName(false);
    }
  }

  async function sendInvite(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (inviting) return;
    const email = inviteEmail.trim();
    setInviting(true);
    setInviteFailure(null);
    try {
      const answer = await apiRequest<unknown>('POST', `${SESSION_API}/team/invites`, {
        body: {
          email,
          role: inviteRole,
          workspaceIds: inviteRole === 'owner' ? null : inviteScope,
        },
      });
      const link = str(answer, 'link');
      setInviteLink(link ? { email, link } : null);
      setAnnouncement(link ? `Invite made for ${email}. Send them the link.` : `Invite sent to ${email}.`);
      setInviteEmail('');
      setInviteScope(null);
      invites.reload();
      queueMicrotask(() => invitesHeading.current?.focus());
    } catch (cause) {
      setInviteFailure(cause);
    } finally {
      setInviting(false);
    }
  }

  async function resend(invite: Invite) {
    if (inviteBusy !== null) return;
    setInviteBusy(invite.id);
    setInviteRowError(null);
    try {
      const answer = await apiRequest<unknown>('POST', `${SESSION_API}/team/invites/${encodeURIComponent(invite.id)}/resend`, {
        body: {},
      });
      const link = str(answer, 'link');
      setInviteLink(link ? { email: invite.email, link } : null);
      setAnnouncement(link ? `New link made for ${invite.email}.` : `Invite sent again to ${invite.email}.`);
      invites.reload();
    } catch (cause) {
      setInviteRowError({ id: invite.id, cause });
    } finally {
      setInviteBusy(null);
    }
  }

  async function revoke() {
    const invite = pendingRevoke;
    if (invite === null) return;
    setRevoking(true);
    setRevokeError(null);
    try {
      await apiRequest('DELETE', `${SESSION_API}/team/invites/${encodeURIComponent(invite.id)}`);
      setPendingRevoke(null);
      setAnnouncement(`The invite to ${invite.email} was revoked.`);
      invites.reload();
      queueMicrotask(() => invitesHeading.current?.focus());
    } catch (cause) {
      setRevokeError(cause);
    } finally {
      setRevoking(false);
    }
  }

  async function switchTo(target: Membership) {
    if (switching !== null) return;
    setSwitching(target.id);
    setSwitchError(null);
    try {
      await apiRequest('POST', `${SESSION_API}/teams/${encodeURIComponent(target.id)}/switch`, {
        body: {},
      });
      // A full navigation: every screen and the workspace in the URL belong to the old team.
      window.location.assign('/app');
    } catch (cause) {
      setSwitchError(cause);
      setSwitching(null);
    }
  }

  async function saveRole(member: Member, role: string) {
    setRoleBusy(member.id);
    setRoleError(null);
    try {
      await apiRequest('PATCH', `${SESSION_API}/team/members/${member.id}`, { body: { role } });
      setAnnouncement(`${member.email} is now ${roleName(role).toLowerCase()}.`);
      setRoleDrafts((drafts) => {
        const next = { ...drafts };
        delete next[member.id];
        return next;
      });
      state.reload();
    } catch (cause) {
      setRoleError({ id: member.id, cause });
    } finally {
      setRoleBusy(null);
    }
  }

  function openAccess(member: Member) {
    setAccessError(null);
    setAccessFor(member.id);
    setAccessDraft(member.workspaceIds);
  }

  async function saveAccess(member: Member) {
    if (accessBusy) return;
    setAccessBusy(true);
    setAccessError(null);
    try {
      await apiRequest('PATCH', `${SESSION_API}/team/members/${member.id}/access`, {
        body: { workspaceIds: accessDraft },
      });
      setAnnouncement(`${member.email} can now reach ${scopeLabel(accessDraft, workspaceList).toLowerCase()}.`);
      setAccessFor(null);
      state.reload();
    } catch (cause) {
      setAccessError(cause);
    } finally {
      setAccessBusy(false);
    }
  }

  async function remove() {
    const member = pendingRemoval;
    if (member === null) return;
    setRemoving(true);
    setRemoveError(null);
    try {
      await apiRequest('DELETE', `${SESSION_API}/team/members/${member.id}`);
      setPendingRemoval(null);
      setAnnouncement(`${member.email} was removed from the team.`);
      state.reload();
      invites.reload();
      queueMicrotask(() => membersHeading.current?.focus());
    } catch (cause) {
      setRemoveError(cause);
    } finally {
      setRemoving(false);
    }
  }

  if (state.error != null && team === null) {
    return <Failed error={state.error} onRetry={state.reload} title="The team could not load." />;
  }

  if (team === null) {
    return <Loading label="Loading the team" rows={4} />;
  }

  const inviteMessage = inviteError(inviteFailure);

  return (
    <div className="lt-screen lt-settings-screen lt-team-screen">
      <p className="lt-sr-only" role="status">
        {announcement}
      </p>

      {teams.data !== null && teams.data.length > 1 && (
        <section aria-labelledby="lt-teams">
          <div className="lt-section-head">
            <h2 id="lt-teams">Your teams</h2>
            <p className="lt-label lt-faint">
              <span className="lt-num">{teams.data.length}</span> teams
            </p>
          </div>

          <p className="lt-faint lt-team-lede">Switching changes the team for every screen in this browser.</p>

          {switchError != null && <Failed error={switchError} title="You are still in the same team." />}

          <ul className="lt-rows lt-settings-list">
            {teams.data.map((entry) => (
              <li key={entry.id} className={entry.current ? 'lt-row lt-row-current' : 'lt-row'}>
                <span className="lt-mono-mark lt-mono-square" data-tone={markTone(entry.id)} aria-hidden="true">
                  {initials(entry.name)}
                </span>
                <div className="lt-row-main">
                  <p className="lt-row-title">
                    {entry.name}
                    {entry.current && <span className="lt-badge">Working here</span>}
                    {entry.status === 'invited' && !entry.current && (
                      <span className="lt-badge">Invited</span>
                    )}
                  </p>
                  <p className="lt-row-meta">
                    <span>You are {roleName(entry.role).toLowerCase()} here</span>
                  </p>
                </div>
                {!entry.current && (
                  <div className="lt-row-actions">
                    <button
                      type="button"
                      className="lt-btn lt-btn-quiet lt-btn-sm"
                      aria-busy={switching === entry.id}
                      aria-disabled={switching !== null}
                      onClick={() => void switchTo(entry)}
                    >
                      {switching === entry.id ? 'Switching' : 'Work in this team'}
                    </button>
                  </div>
                )}
              </li>
            ))}
          </ul>
        </section>
      )}

      <section aria-labelledby="lt-team-name">
        <div className="lt-section-head">
          <h2 id="lt-team-name">Team name</h2>
        </div>

        {admin ? (
          <form className="lt-panel lt-team-name" onSubmit={saveName} noValidate>
            <div className="lt-field lt-settings-narrow">
              <label htmlFor="lt-name">Name</label>
              <input
                id="lt-name"
                className="lt-input"
                value={nameValue}
                maxLength={80}
                onChange={(event) => setNameDraft(event.target.value)}
                aria-describedby="lt-name-hint"
              />
            </div>
            {nameError != null && <Failed error={nameError} title="The name was not saved." />}
            <div className="lt-settings-foot">
              <p id="lt-name-hint">Shown on invoices and invites. Not on anything you publish.</p>
              <button
                type="submit"
                className="lt-btn lt-btn-quiet lt-btn-sm"
                aria-busy={savingName}
                aria-disabled={!nameDirty || savingName}
              >
                {savingName ? 'Saving' : 'Save name'}
              </button>
            </div>
          </form>
        ) : (
          <div className="lt-panel lt-team-card">
            <span className="lt-mono-mark lt-mono-square" data-tone={markTone(team.id || team.name)} aria-hidden="true">
              {initials(team.name)}
            </span>
            <div>
              <p className="lt-team-card-name">{team.name}</p>
              <p className="lt-label lt-faint">You are {roleName(team.yourRole ?? '').toLowerCase()} here.</p>
            </div>
          </div>
        )}
      </section>

      <section aria-labelledby="lt-members">
        <div className="lt-section-head">
          <h2 id="lt-members" tabIndex={-1} ref={membersHeading}>
            Members
          </h2>
          <p className="lt-label lt-faint">
            {seats !== null ? (
              <span className="lt-num">{seatsLabel(seats)}</span>
            ) : (
              <>
                <span className="lt-num">{team.members.length}</span>{' '}
                {team.members.length === 1 ? 'person' : 'people'}
              </>
            )}
          </p>
        </div>

        {team.members.length === 0 ? (
          <Empty
            title="The member list came back empty"
            action={
              <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" onClick={state.reload}>
                Load it again
              </button>
            }
          >
            You are signed in to this team, so this cannot be right. Load it again before you change
            anything.
          </Empty>
        ) : (
          <ul className={state.pending ? 'lt-rows lt-settings-list lt-refreshing' : 'lt-rows lt-settings-list'}>
            {team.members.map((member) => {
              const you = member.id === team.youId;
              const lastOwner = member.role === 'owner' && owners <= 1;
              // An admin cannot change an owner; only an owner can.
              const locked = !admin || (member.role === 'owner' && team.yourRole !== 'owner');
              const busy = roleBusy === member.id;
              const current = normalRole(member.role);
              const draft = roleDrafts[member.id] ?? current;
              const changed = draft !== current;
              const failure = roleError?.id === member.id ? roleError.cause : null;
              const selectId = `lt-role-${member.id}`;
              const pendingId = `lt-role-pending-${member.id}`;
              const editingAccess = accessFor === member.id;

              return (
                <li key={member.id} className="lt-row">
                  <span className="lt-mono-mark" data-tone={markTone(member.id)} aria-hidden="true">
                    {initials(member.name ?? member.email)}
                  </span>

                  <div className="lt-row-main">
                    <p className="lt-row-title">
                      {member.name ?? member.email}
                      {locked && (
                        <span className="lt-badge lt-role-badge" data-tone={ROLE_TONE[normalRole(member.role)]}>
                          {roleName(member.role)}
                        </span>
                      )}
                      {you && <span className="lt-badge">You</span>}
                      {member.status === 'invited' && (
                        <span className="lt-badge">Never opened this team</span>
                      )}
                      {member.status === 'deleted' && (
                        <span className="lt-badge lt-badge-bad">Account closed</span>
                      )}
                    </p>
                    <p className="lt-row-meta">
                      <span>{member.email}</span>
                      <span>
                        {member.role === 'owner'
                          ? 'All workspaces'
                          : scopeLabel(member.workspaceIds, workspaceList)}
                      </span>
                      <span>Last signed in {agoLabel(member.lastActiveAt, 'never')}</span>
                    </p>
                  </div>

                  {locked ? null : lastOwner ? (
                    <div className="lt-row-actions">
                      <p className="lt-role-fixed">
                        <strong>{roleName(member.role)}.</strong> The last owner cannot be demoted or
                        removed. Make someone else an owner first.
                      </p>
                    </div>
                  ) : (
                    <>
                      <div className="lt-row-actions">
                        <div className="lt-field lt-role-field">
                          <label htmlFor={selectId} className="lt-sr-only">
                            Role for {member.email}
                          </label>
                          <select
                            id={selectId}
                            className="lt-select"
                            value={draft}
                            onChange={(event) =>
                              setRoleDrafts((drafts) => ({ ...drafts, [member.id]: event.target.value }))
                            }
                          >
                            {roles.map((role) => (
                              <option key={role.id} value={role.id}>
                                {role.name}
                              </option>
                            ))}
                          </select>
                        </div>

                        <button
                          type="button"
                          className="lt-btn lt-btn-quiet lt-btn-sm"
                          aria-busy={busy}
                          aria-disabled={!changed || busy}
                          aria-describedby={changed ? pendingId : undefined}
                          onClick={() => {
                            if (!changed || busy) return;
                            void saveRole(member, draft);
                          }}
                        >
                          {busy ? 'Saving' : 'Save role'}
                          <span className="lt-sr-only"> for {member.email}</span>
                        </button>

                        {member.role !== 'owner' && (
                          <button
                            type="button"
                            className="lt-btn lt-btn-quiet lt-btn-sm"
                            aria-expanded={editingAccess}
                            onClick={() => (editingAccess ? setAccessFor(null) : openAccess(member))}
                          >
                            Access
                            <span className="lt-sr-only"> for {member.email}</span>
                          </button>
                        )}

                        <button
                          type="button"
                          className="lt-btn lt-btn-quiet lt-btn-sm"
                          onClick={() => {
                            setRemoveError(null);
                            setPendingRemoval(member);
                          }}
                        >
                          Remove
                          <span className="lt-sr-only"> {member.email}</span>
                        </button>
                      </div>

                      {changed && (
                        <p className="lt-row-meta lt-note-inline" id={pendingId}>
                          Not saved yet. {roleName(draft)}: {roleGrants(draft)}
                          {you ? ' This changes your own access.' : ''}
                        </p>
                      )}
                    </>
                  )}

                  {editingAccess && (
                    <div className="lt-note-inline lt-access">
                      <WorkspaceScope
                        id={`lt-access-${member.id}`}
                        value={accessDraft}
                        workspaces={workspaces.data}
                        onChange={setAccessDraft}
                      />
                      <div className="lt-cluster">
                        <button
                          type="button"
                          className="lt-btn lt-btn-primary lt-btn-sm"
                          aria-busy={accessBusy}
                          aria-disabled={accessBusy}
                          onClick={() => void saveAccess(member)}
                        >
                          {accessBusy ? 'Saving' : 'Save access'}
                        </button>
                        <button
                          type="button"
                          className="lt-btn lt-btn-quiet lt-btn-sm"
                          onClick={() => setAccessFor(null)}
                        >
                          Cancel
                        </button>
                      </div>
                      {accessError != null && (
                        <Failed error={accessError} title="Access was not changed." />
                      )}
                    </div>
                  )}

                  {failure != null && (
                    <div className="lt-note-inline">
                      <Failed
                        error={failure}
                        title={`${member.email} was not changed.`}
                        onRetry={() => void saveRole(member, draft)}
                      />
                    </div>
                  )}
                </li>
              );
            })}
          </ul>
        )}
      </section>

      {admin && (
        <section aria-labelledby="lt-invites">
          <div className="lt-section-head">
            <h2 id="lt-invites" tabIndex={-1} ref={invitesHeading}>
              Pending invites
            </h2>
          </div>

          {invites.error != null && invites.data === null ? (
            <Failed error={invites.error} onRetry={invites.reload} title="Invites could not load." />
          ) : invites.data === null ? (
            <Loading label="Loading invites" rows={2} />
          ) : invites.data.invites.length === 0 ? (
            <Empty title="No pending invites" mascot="sleep">
              Invite someone below. They get an email with a link to join.
            </Empty>
          ) : (
            <ul className={invites.pending ? 'lt-rows lt-settings-list lt-refreshing' : 'lt-rows lt-settings-list'}>
              {invites.data.invites.map((invite) => {
                const busy = inviteBusy === invite.id;
                const failure = inviteRowError?.id === invite.id ? inviteRowError.cause : null;
                return (
                  <li key={invite.id} className="lt-row">
                    <span className="lt-mono-mark lt-mono-pending" aria-hidden="true">
                      {initials(invite.email)}
                    </span>
                    <div className="lt-row-main">
                      <p className="lt-row-title">
                        {invite.email}
                        {invite.expired && <span className="lt-badge lt-badge-warn">Expired</span>}
                      </p>
                      <p className="lt-row-meta">
                        <span>
                          <span className="lt-badge lt-role-badge" data-tone={ROLE_TONE[normalRole(invite.role)]}>
                            {roleName(invite.role)}
                          </span>
                        </span>
                        <span>
                          {invite.role === 'owner'
                            ? 'All workspaces'
                            : scopeLabel(invite.workspaceIds, workspaceList)}
                        </span>
                        {!invite.expired && invite.expiresAt !== null && (
                          <span>Expires {dateLabel(invite.expiresAt)}</span>
                        )}
                        {invite.lastSentAt !== null && <span>Sent {agoLabel(invite.lastSentAt)}</span>}
                      </p>
                    </div>
                    <div className="lt-row-actions">
                      <button
                        type="button"
                        className="lt-btn lt-btn-quiet lt-btn-sm"
                        aria-busy={busy}
                        aria-disabled={inviteBusy !== null}
                        onClick={() => void resend(invite)}
                      >
                        {busy ? 'Sending' : 'Resend'}
                        <span className="lt-sr-only"> to {invite.email}</span>
                      </button>
                      <button
                        type="button"
                        className="lt-btn lt-btn-quiet lt-btn-sm"
                        onClick={() => {
                          setRevokeError(null);
                          setPendingRevoke(invite);
                        }}
                      >
                        Revoke
                        <span className="lt-sr-only"> the invite to {invite.email}</span>
                      </button>
                    </div>
                    {failure != null && (
                      <div className="lt-note-inline">
                        <Failed error={failure} title="The invite was not sent again." />
                      </div>
                    )}
                  </li>
                );
              })}
            </ul>
          )}
        </section>
      )}

      {admin && (
        <section aria-labelledby="lt-invite">
          <div className="lt-section-head">
            <h2 id="lt-invite">Invite someone</h2>
            {seats !== null && <p className="lt-label lt-faint">{seatsLabel(seats)} in use</p>}
          </div>

          <form className="lt-panel lt-team-invite" onSubmit={sendInvite} noValidate>
            <div className="lt-team-invite-row">
              <div className="lt-field lt-team-invite-email">
                <label htmlFor="lt-invite-email">Email</label>
                <input
                  id="lt-invite-email"
                  className="lt-input"
                  type="email"
                  autoComplete="off"
                  value={inviteEmail}
                  onChange={(event) => setInviteEmail(event.target.value)}
                  required
                />
              </div>
              <div className="lt-field lt-team-invite-role">
                <label htmlFor="lt-invite-role">Role</label>
                <select
                  id="lt-invite-role"
                  className="lt-select"
                  value={inviteRole}
                  onChange={(event) => setInviteRole(event.target.value as RoleId)}
                  aria-describedby="lt-invite-role-hint"
                >
                  {roles.map((role) => (
                    <option key={role.id} value={role.id}>
                      {role.name}
                    </option>
                  ))}
                </select>
                <p className="lt-field-hint lt-faint" id="lt-invite-role-hint">
                  {roleGrants(inviteRole)}
                </p>
              </div>

              {inviteRole === 'owner' ? (
                <p className="lt-field-hint lt-faint lt-team-invite-owner">Owners always reach every workspace.</p>
              ) : (
                <WorkspaceScope
                  id="lt-invite"
                  value={inviteScope}
                  workspaces={workspaces.data}
                  onChange={setInviteScope}
                />
              )}
            </div>

            {inviteFailure != null &&
              (inviteMessage !== null ? (
                <p className="lt-error" role="alert">
                  {inviteMessage}
                </p>
              ) : (
                <Failed error={inviteFailure} title="The invite was not sent." />
              ))}

            <div className="lt-settings-foot">
              <button type="submit" className="lt-btn lt-btn-primary lt-btn-sm" aria-busy={inviting}>
                {inviting ? 'Sending' : 'Send invite'}
              </button>
            </div>
          </form>

          {inviteLink !== null && (
            <p className="lt-team-lede">
              This instance sends no email. Send this link to {inviteLink.email}: <code>{inviteLink.link}</code>{' '}
              <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" onClick={() => void navigator.clipboard?.writeText(inviteLink.link)}>
                Copy link
              </button>
            </p>
          )}

          <dl className="lt-kv lt-roles">
            {roles.map((role) => (
              <div key={role.id} data-tone={ROLE_TONE[role.id]}>
                <dt>{role.name}</dt>
                <dd>{role.grants}</dd>
              </div>
            ))}
          </dl>
        </section>
      )}

      <section aria-labelledby="lt-security">
        <div className="lt-section-head">
          <h2 id="lt-security">Your sign-in</h2>
        </div>
        <div className="lt-panel lt-team-2fa">
          <span className="lt-team-2fa-mark" aria-hidden="true">
            <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round" focusable="false">
              <rect x="4" y="10.5" width="16" height="10" rx="2.5" />
              <path d="M8 10.5V7.5a4 4 0 0 1 8 0v3" />
              <circle cx="12" cy="15.5" r="1.25" />
            </svg>
          </span>
          <p className="lt-dim">Two-factor authentication is set per person. Turn it on for yourself.</p>
          <p className="lt-row-actions lt-security-action">
            <a className="lt-btn lt-btn-quiet lt-btn-sm" href="/app/security/totp">
              Set up two-factor authentication
            </a>
          </p>
        </div>
      </section>

      <Confirm
        open={pendingRemoval !== null}
        title={`Remove ${pendingRemoval?.email ?? ''}?`}
        confirmLabel="Remove from team"
        busyLabel="Removing"
        tone="danger"
        busy={removing}
        error={removeError}
        cost={<strong>They lose access immediately.</strong>}
        onCancel={() => {
          if (removing) return;
          setPendingRemoval(null);
          setRemoveError(null);
        }}
        onConfirm={() => void remove()}
      >
        <p>Their sessions end. Content they made stays in the workspace, and scheduled posts still publish.</p>
      </Confirm>

      <Confirm
        open={pendingRevoke !== null}
        title={`Revoke the invite to ${pendingRevoke?.email ?? ''}?`}
        confirmLabel="Revoke invite"
        busyLabel="Revoking"
        tone="danger"
        busy={revoking}
        error={revokeError}
        onCancel={() => {
          if (revoking) return;
          setPendingRevoke(null);
          setRevokeError(null);
        }}
        onConfirm={() => void revoke()}
      >
        <p>The link in their email stops working. You can invite them again later.</p>
      </Confirm>
    </div>
  );
}
