-- One ViceVox connection per team, made with OAuth or a pasted API key, instead of a key sealed on
-- each account. Accounts keep their rows and ids; they post with the team's connection.
--
-- `vicevox_oauth_clients` holds the OAuth client this instance registered with ViceVox (RFC 7591),
-- one per issuer and redirect URI: a new public address registers again. It belongs to the
-- instance, not to a team, so its policy is written by hand and lets every app session read and
-- register it. The secret is sealed by the token vault.
--
-- `vicevox_connections` holds the team's credential, every secret sealed by the token vault and
-- bound to the team. A refresh locks the row (`select ... for update`), so one refresh runs per
-- grant: ViceVox revokes a grant when an old refresh token comes back. A connection that ViceVox
-- ended keeps its row with `needs_reconnect` and a reason, and its secrets are destroyed.
--
-- The keys sealed on accounts were bound to the account, so they cannot move to the team: the
-- column goes, and each team connects ViceVox once. Accounts stay `connected` and post again then.

create table vicevox_oauth_clients (
    client_id text primary key
        constraint vicevox_oauth_clients_id_bounded check (length(client_id) between 1 and 200),
    issuer text not null
        constraint vicevox_oauth_clients_issuer_bounded check (length(issuer) between 1 and 200),
    redirect_uri text not null
        constraint vicevox_oauth_clients_redirect_bounded check (length(redirect_uri) between 1 and 2048),
    client_secret_encrypted text,
    created_at timestamptz not null default now()
);

create unique index vicevox_oauth_clients_redirect_key
    on vicevox_oauth_clients (issuer, redirect_uri);

alter table vicevox_oauth_clients enable row level security;
alter table vicevox_oauth_clients force row level security;
create policy vicevox_oauth_clients_instance on vicevox_oauth_clients
    for all
    using (true)
    with check (true);

-- No update or delete: a registration is written once.
grant select, insert on vicevox_oauth_clients to looptake_app;


create table vicevox_connections (
    team_id uuid primary key references teams (id) on delete cascade,

    method text not null
        constraint vicevox_connections_method_valid check (method in ('oauth', 'api_key')),
    status text not null
        constraint vicevox_connections_status_valid check (status in ('connected', 'needs_reconnect')),

    access_token_encrypted text,
    refresh_token_encrypted text,
    access_expires_at timestamptz,
    client_id text references vicevox_oauth_clients (client_id),

    -- The permissions ViceVox granted, or the ones an API key holds.
    scopes text[] not null default '{}',
    -- The ViceVox organization's name, when ViceVox said it.
    organization_name text
        constraint vicevox_connections_organization_bounded check (length(organization_name) <= 200),
    -- Why a reconnect is needed, in words a person can act on.
    last_error text
        constraint vicevox_connections_error_bounded check (length(last_error) <= 500),

    connected_by uuid references users (id) on delete set null,
    connected_at timestamptz not null,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),

    -- A working connection has its secrets and no error; one that needs a reconnect has neither
    -- secret and says why.
    constraint vicevox_connections_connected_has_secrets check (
        (status = 'connected'
            and access_token_encrypted is not null
            and last_error is null
            and (method = 'api_key') = (refresh_token_encrypted is null)
            and (method = 'api_key') = (access_expires_at is null)
            and (method = 'api_key') = (client_id is null))
        or
        (status = 'needs_reconnect'
            and access_token_encrypted is null
            and refresh_token_encrypted is null
            and access_expires_at is null
            and last_error is not null)
    )
);

select looptake_attach_updated_at('vicevox_connections');
select looptake_enable_tenant_rls('vicevox_connections');

grant select, insert, update, delete on vicevox_connections to looptake_app;


alter table social_accounts drop column access_token_encrypted;
