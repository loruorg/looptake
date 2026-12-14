-- Consent to build a likeness of a real person, and the artefact it rests on.
--
-- `influencers.consent_status` is the current answer, read by every render path without a join.
-- `influencer_consents` is the append-only history, the evidence; a withdrawal never erases it.
-- A row records an attestation by the customer that they hold a release. It does not mean the
-- subject was contacted or agreed.


-- Current answer. Null means none was ever recorded (rows that predate this migration). No default:
-- any default would be a false claim or would disable existing presenters.
-- `looptake_core::consent::permits_new_render` treats null as unrecorded and allows rendering.
alter table influencers add column consent_status text
    constraint influencers_consent_status_valid
        check (consent_status is null or consent_status in ('not_required', 'attested', 'withdrawn', 'refused'));

-- Partial: render paths only care about the rare withdrawals and refusals.
create index influencers_consent_blocked_idx
    on influencers (workspace_id, consent_status)
    where consent_status in ('withdrawn', 'refused');

comment on column influencers.consent_status is
    'Current consent state, folded from influencer_consents. NULL means unrecorded (predates 0030), never "refused".';


-- The history. Append-only, like `audit_log` and `credit_ledger`.
create table influencer_consents (
    id uuid primary key,

    team_id uuid not null,
    workspace_id uuid not null,
    influencer_id uuid not null references influencers (id) on delete cascade,

    -- What was done, not what is true now. `not_required` is a status, never an act, so it is absent.
    action text not null
        constraint influencer_consents_action_valid check (action in ('attest', 'withdraw', 'refuse')),

    subject_kind text not null
        constraint influencer_consents_subject_valid check (subject_kind in ('synthetic', 'real_person')),

    -- The person, as the customer named them. Null for a synthetic character; never validated.
    subject_name text,

    -- The attestation in the customer's own words, verbatim.
    statement text not null
        constraint influencer_consents_statement_present check (length(btrim(statement)) > 0),

    -- Artefact location: a `looptake_storage::StorageKey` under `invoice/`, the retention class that
    -- never expires. Null for withdrawals and synthetic characters; required for `attest` (see below).
    artefact_key text,
    artefact_kind text
        constraint influencer_consents_artefact_kind_valid
            check (artefact_kind is null or artefact_kind in ('written_release', 'recorded_statement')),
    artefact_bytes bigint
        constraint influencer_consents_artefact_bytes_non_negative check (artefact_bytes is null or artefact_bytes >= 0),
    -- SHA-256 (hex) of the stored bytes, written once the artefact is verified, to prove it is unchanged.
    artefact_sha256 text,

    -- Who attested, captured at the time, with the same vocabulary as `audit_log.actor_type`.
    actor_type text not null
        constraint influencer_consents_actor_type_valid check (actor_type in ('user', 'api_key', 'system')),
    actor_id uuid,
    actor_label text,

    ip_address text,
    user_agent text,

    created_at timestamptz not null default now(),

    -- An attestation must carry an artefact; enforced here, not only in the handler.
    constraint influencer_consents_attestation_has_an_artefact
        check (action <> 'attest' or (artefact_key is not null and artefact_kind is not null)),

    -- ...and only a real person can have an artefact.
    constraint influencer_consents_synthetic_holds_no_release
        check (subject_kind <> 'synthetic' or artefact_key is null),

    constraint influencer_consents_workspace_fk foreign key (team_id, workspace_id)
        references workspaces (team_id, id) on delete cascade
);

-- History of one likeness, newest first.
create index influencer_consents_influencer_idx on influencer_consents (influencer_id, created_at desc, id desc);

-- Everything attested in one workspace, in order.
create index influencer_consents_workspace_idx on influencer_consents (workspace_id, created_at desc, id desc);

-- No `updated_at` and no trigger: rows are never updated (enforced by the grant below).
select looptake_enable_tenant_rls('influencer_consents');

-- Append-only by grant, like `credit_ledger` and `audit_log`.
grant select, insert on influencer_consents to looptake_app;

comment on table influencer_consents is
    'Append-only. The application role holds insert and select only; the same treatment as audit_log (0023, 0025).';

-- Deleting an influencer cascades this away on purpose; the evidence survives elsewhere. The artefact
-- is under `invoice/`, which `RetentionClass::permits_delete` refuses to delete, and the
-- `influencer.consent.attested` audit entry has no foreign key to the influencer or workspace, and
-- the app role cannot delete audit rows.
--
-- `audit_log` has one foreign key, `0023:7`: `team_id uuid not null references teams (id) on delete cascade`.
-- So a team delete would take the audit log. No hard team delete exists today; whoever adds one must
-- decide whether it may take the audit trail (see
-- `crates/db/src/audit.rs::a_team_delete_would_cascade_this_log_away_and_the_withheld_grant_would_not_stop_it`).
select looptake_assert_rls_complete();
