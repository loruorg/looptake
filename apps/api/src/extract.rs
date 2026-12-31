//! The extractors, which are the access control.
//!
//! A handler that takes [`Scoped<PostsWrite>`] cannot run without `posts:write`. `/api/v1`
//! accepts an API key or the session cookie, both resolved to the same [`Auth`]; `/api/session`
//! accepts only the cookie ([`SessionAuth`]), so a leaked key cannot make itself permanent.
//! Checks run authenticate, then scope, then existence, so a narrow key cannot enumerate ids.

use std::marker::PhantomData;

use axum::extract::{FromRequest, FromRequestParts, Request};
use axum::http::request::Parts;
use axum::http::{HeaderMap, header};
use looptake_core::{ApiKeyId, OAuthScope, Scope, ScopeSet, TeamId, UserId, WorkspaceId};
use looptake_db::api_keys::KeyEnvironment;
use looptake_db::teams::members::Role;

use crate::cookie;
use crate::error::ApiError;
use crate::state::AppState;

/// The header an API key may arrive in instead of `Authorization`.
///
/// For clients that cannot set `Authorization`: some no-code tools reserve it for their own auth.
pub const API_KEY_HEADER: &str = "x-api-key";

/// A resolved caller: a team, what it may do, and who it is when there is a person behind it.
#[derive(Debug, Clone)]
pub struct Auth {
    /// The tenant every query is scoped to.
    pub team: TeamId,
    /// What this credential may do. A key carries its own set; a session carries the set its
    /// member role grants.
    pub scopes: ScopeSet,
    /// A key narrowed to one workspace cannot reach another one even with `workspaces:read`,
    /// which is what makes such a key safe to hand to an agency.
    pub workspace_pin: Option<WorkspaceId>,
    /// The workspaces a session member is limited to. `None` is every workspace.
    pub workspaces: Option<Vec<WorkspaceId>>,
    /// The person, when the credential is a session. `None` for a key: a key acts for a team, and
    /// attributing its writes to whoever created it would put a fabricated name on an audit row.
    pub user: Option<UserId>,
    /// The member's role, when the credential is a session.
    pub role: Option<Role>,
    /// The key's id, for the rate-limit bucket and for `GET /me`.
    pub key: Option<ApiKeyId>,
    /// The row id of the session that authenticated this request. `None` for a key.
    ///
    /// Carried from the resolver, not re-read from the cookie: `sessions::revoke_others_for_user`
    /// spares this id, so a wrong recomputation would sign out the wrong device.
    pub session: Option<uuid::Uuid>,
    /// Which environment this credential acts in.
    ///
    /// A session is always [`KeyEnvironment::Live`]. A key carries its own, from its stored
    /// prefix; this is why `lt_test_` reaches no platform.
    pub environment: KeyEnvironment,
    /// The OAuth grant, when the credential is an OAuth access token. `None` for a key or a
    /// session.
    pub grant: Option<OAuthGrant>,
}

/// What an OAuth access token was granted, beside the scopes it resolved to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OAuthGrant {
    /// The grant row. The rate-limit bucket and the connected apps list key on it.
    pub id: uuid::Uuid,
    /// The words the person approved. [`Auth::scopes`] is these, mapped and cut down to the
    /// member's role; the hosted MCP endpoint reads the words to tell a client which one to ask
    /// for.
    pub words: Vec<OAuthScope>,
}

/// Marks a request the hosted MCP endpoint built for a `/api/v1` handler.
///
/// A request extension, not a header: a client cannot set one, so an OAuth access token, whose
/// audience is the MCP server, is honoured on `/api/v1` only when MCP dispatched the call.
/// `bucket` is the rate-limit bucket the caller counts against, which for an OAuth token is its
/// grant, so a refreshed token does not start an empty window.
#[derive(Debug, Clone)]
pub struct ViaMcp {
    pub bucket: String,
}

impl Auth {
    /// The bucket this caller is rate limited under.
    ///
    /// The key id where there is one, the session's user otherwise. Not the team: two keys on one
    /// team must not throttle each other.
    #[must_use]
    pub fn limit_key(&self) -> String {
        match (self.key, self.user) {
            (Some(key), _) => format!("key:{key}"),
            (None, Some(user)) => format!("user:{user}"),
            (None, None) => format!("team:{}", self.team),
        }
    }

    /// Whether work this caller authorises may reach `ViceVox`.
    ///
    /// Read by `POST /posts` and `POST /automations/{id}/launch` and carried onto the job payload,
    /// so it is decided once at queueing time, not re-derived when the job runs.
    #[must_use]
    pub const fn reaches_platforms(&self) -> bool {
        self.environment.reaches_platforms()
    }

    /// Refuse unless this caller carries `scope`.
    ///
    /// # Errors
    ///
    /// [`ApiError::ForbiddenScope`], which names the missing scope — safe, because the caller has
    /// already proved they hold a valid credential.
    pub fn require(&self, scope: Scope) -> Result<(), ApiError> {
        if self.scopes.allows(scope) {
            Ok(())
        } else {
            Err(ApiError::ForbiddenScope(scope))
        }
    }

    /// Refuse unless this caller is a signed-in member with at least `role`.
    ///
    /// [`rank`] orders administrative authority only (billing, membership, connections). Content
    /// capabilities are [`Scope`]s, checked by [`Auth::require`] and [`Scoped`]. Callers ask only
    /// for `Owner` or `Admin`.
    ///
    /// # Errors
    ///
    /// [`ApiError::ForbiddenRole`].
    pub fn require_role(&self, needed: Role) -> Result<(), ApiError> {
        let held = self.role.ok_or(ApiError::ForbiddenRole)?;
        if rank(held) >= rank(needed) {
            Ok(())
        } else {
            Err(ApiError::ForbiddenRole)
        }
    }

    /// The workspace to act on, given the caller's `workspaceId` parameter.
    ///
    /// A key pinned to one workspace may only ever name that one; asking for another is a
    /// not-found rather than a 403, for the same reason a resource in another team is.
    ///
    /// # Errors
    ///
    /// [`ApiError::NotFound`] when a pinned key names a different workspace.
    pub fn resolve_workspace(
        &self,
        requested: Option<WorkspaceId>,
    ) -> Result<Option<WorkspaceId>, ApiError> {
        let resolved = match (self.workspace_pin, requested) {
            (Some(pin), Some(asked)) if pin != asked => return Err(ApiError::NotFound),
            (Some(pin), _) => Some(pin),
            (None, asked) => asked,
        };
        if let Some(id) = resolved {
            self.may_reach(id)?;
        }
        Ok(resolved)
    }

    /// Refuse a workspace this caller is not assigned to, as a not-found.
    ///
    /// # Errors
    ///
    /// [`ApiError::NotFound`].
    pub fn may_reach(&self, workspace: WorkspaceId) -> Result<(), ApiError> {
        let pinned_elsewhere = self.workspace_pin.is_some_and(|pin| pin != workspace);
        let unassigned = self
            .workspaces
            .as_ref()
            .is_some_and(|list| !list.contains(&workspace));
        if pinned_elsewhere || unassigned {
            Err(ApiError::NotFound)
        } else {
            Ok(())
        }
    }

    /// Whether this caller is a client seat.
    #[must_use]
    pub fn is_client(&self) -> bool {
        self.role == Some(Role::Client)
    }
}

/// Administrative authority only. Owner outranks admin outranks member; the two narrow seats have
/// none, so they sit below all three and satisfy no role check any handler makes.
const fn rank(role: Role) -> u8 {
    match role {
        Role::Owner => 3,
        Role::Admin => 2,
        Role::Editor => 1,
        // A reviewer holds a scope a member does not; neither may touch billing, membership or
        // an OAuth connection, which is all this number answers.
        Role::Reviewer | Role::Contributor | Role::Client => 0,
    }
}

/// What a member role grants on `/api/v1`.
///
/// Mirrors the role copy in `TeamSettings.tsx`: owners and admins get every scope, a member all
/// but `automations:write`. Reviewer: every read plus `posts:approve`, no write. Contributor: a
/// member's set; their posts are created `pending` (`Role::always_needs_approval`). A member does
/// not hold `posts:approve`, so no seat below admin can clear its own work. Session-only powers
/// (billing, keys, membership, connections) are role checks on `/api/session`, not scopes.
fn scopes_for_role(role: Role) -> ScopeSet {
    match role {
        Role::Owner | Role::Admin => ScopeSet::all(),
        Role::Editor | Role::Contributor => {
            let mut scopes = ScopeSet::all();
            scopes.remove(Scope::AutomationsWrite);
            scopes.remove(Scope::PostsApprove);
            // Provider keys are the team's money at a provider: owners and admins only.
            scopes.remove(Scope::ProvidersWrite);
            scopes
        }
        // A client sees and decides; it never generates or publishes. Its reach is narrowed to
        // its assigned workspaces by `Auth::workspaces`, not here.
        Role::Reviewer | Role::Client => ScopeSet::new(
            Scope::ALL
                .iter()
                .copied()
                .filter(|scope| !scope.is_write() || *scope == Scope::PostsApprove),
        ),
    }
}

/// Resolve either credential.
///
/// Returns the same [`ApiError::Unauthorized`] for every failure — missing header, malformed
/// header, unknown digest, revoked key, expired key, dead session, a user who no longer exists, a
/// session pointing at a team the person has left. The variant has nowhere to put the difference.
/// An OAuth access token resolves only when `via_mcp`: its audience is the MCP server.
async fn resolve(headers: &HeaderMap, state: &AppState, via_mcp: bool) -> Result<Auth, ApiError> {
    if let Some(presented) = bearer_key(headers) {
        if presented.starts_with(crate::oauth::ACCESS_PREFIX) {
            return if via_mcp {
                resolve_oauth(&presented, state).await
            } else {
                Err(ApiError::Unauthorized)
            };
        }
        return resolve_key(&presented, state).await;
    }
    resolve_session(headers, state).await
}

/// Resolve an OAuth access token to the person and team it was granted for.
///
/// The token must be live, its grant unrevoked, its audience the MCP resource. Like a session, the
/// person and their membership are re-read on every request, and the token's scopes are cut down
/// to what the member's role grants now, so a demotion or a removal takes effect at once. A token
/// carries no role: it satisfies no role check, as a key does not.
async fn resolve_oauth(presented: &str, state: &AppState) -> Result<Auth, ApiError> {
    let record = state
        .store
        .authenticate_oauth_token(&crate::crypto::digest(presented))
        .await
        .map_err(|error| {
            tracing::error!(error = %error, "oauth token lookup failed");
            ApiError::Internal
        })?
        .ok_or(ApiError::Unauthorized)?;
    let now = state.clock.now();
    if record.kind != looptake_db::oauth::TokenKind::Access
        || !record.is_usable(now)
        || record.resource != crate::oauth::resource(state)
    {
        return Err(ApiError::Unauthorized);
    }

    let user = state
        .store
        .find_user(record.user_id)
        .await
        .map_err(|_| ApiError::Internal)?
        .filter(looptake_db::users::User::is_active)
        .ok_or(ApiError::Unauthorized)?;
    let membership = state
        .store
        .membership(record.team_id, user.id)
        .await
        .map_err(|_| ApiError::Internal)?
        .ok_or(ApiError::Unauthorized)?;

    if let Err(error) = state.store.touch_oauth_grant(record.grant_id, now).await {
        tracing::warn!(error = %error, "could not record oauth grant use");
    }

    let words = crate::oauth::stored_scopes(&record.scopes);
    let role = scopes_for_role(membership.role);
    let scopes = OAuthScope::expand(&words)
        .iter()
        .copied()
        .filter(|scope| role.allows(*scope))
        .collect();
    Ok(Auth {
        team: record.team_id,
        scopes,
        workspace_pin: None,
        workspaces: membership.workspace_ids.clone(),
        user: Some(user.id),
        role: None,
        key: None,
        session: None,
        environment: KeyEnvironment::Live,
        grant: Some(OAuthGrant {
            id: record.grant_id,
            words,
        }),
    })
}

/// The key a request presented, from either accepted header.
fn bearer_key(headers: &HeaderMap) -> Option<String> {
    if let Some(value) = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        && let Some(token) = value
            .strip_prefix("Bearer ")
            .or_else(|| value.strip_prefix("bearer "))
    {
        let token = token.trim();
        if !token.is_empty() {
            return Some(token.to_owned());
        }
    }
    headers
        .get(API_KEY_HEADER)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

async fn resolve_key(presented: &str, state: &AppState) -> Result<Auth, ApiError> {
    resolve_key_record(presented, state)
        .await
        .map(|(auth, _)| auth)
}

async fn resolve_key_record(
    presented: &str,
    state: &AppState,
) -> Result<(Auth, looptake_db::api_keys::AuthenticatedKey), ApiError> {
    let digest = crate::crypto::digest(presented);
    let record = state
        .store
        .authenticate_key(&digest)
        .await
        .map_err(|error| {
            tracing::error!(error = %error, "key lookup failed");
            ApiError::Internal
        })?
        .ok_or(ApiError::Unauthorized)?;

    let now = state.clock.now();
    // Revocation and expiry are asked of the record, not re-derived here.
    if !record.is_usable(now) {
        return Err(ApiError::Unauthorized);
    }

    // Best effort. A failure to record the last use must not fail the request it was recording.
    if let Err(error) = state.store.touch_key(record.id, now).await {
        tracing::warn!(error = %error, "could not record key use");
    }

    let auth = Auth {
        team: record.team_id,
        scopes: record.scopes.clone(),
        workspace_pin: record.workspace_id,
        workspaces: None,
        user: None,
        role: None,
        key: Some(record.id),
        session: None,
        environment: record.environment(),
        grant: None,
    };
    Ok((auth, record))
}

/// Resolve the session cookie alone. The OAuth authorization endpoint asks whether the browser is
/// signed in.
pub(crate) async fn resolve_session(
    headers: &HeaderMap,
    state: &AppState,
) -> Result<Auth, ApiError> {
    let name = cookie::session_cookie_name(
        state.config.cookie_domain.as_ref(),
        state.config.secure_cookies,
    );
    let raw = cookie::read_from(headers, name).ok_or(ApiError::Unauthorized)?;
    let now = state.clock.now();

    let session = state
        .store
        .find_session(&crate::crypto::digest(&raw), now)
        .await
        .map_err(|error| {
            tracing::error!(error = %error, "session lookup failed");
            ApiError::Internal
        })?
        .ok_or(ApiError::Unauthorized)?;

    // A session with no team has nowhere to act, so it is a credential failure.
    let team = session.team_id.ok_or(ApiError::Unauthorized)?;

    let user = state
        .store
        .find_user(session.user_id)
        .await
        .map_err(|_| ApiError::Internal)?
        .ok_or(ApiError::Unauthorized)?;

    // A deleted account authenticates nothing. `users::find_by_id` returns deleted rows and
    // `sessions` has no join to `users`, so this check is the only one.
    if !user.is_active() {
        return Err(ApiError::Unauthorized);
    }

    // Membership is re-read per request rather than trusted from the session, so removing somebody
    // from a team ends their access on their next request rather than in thirty days.
    let membership = state
        .store
        .membership(team, user.id)
        .await
        .map_err(|_| ApiError::Internal)?
        .ok_or(ApiError::Unauthorized)?;

    // Slide the window. A session in daily use never expires under somebody mid-review.
    if let Err(error) = state
        .store
        .touch_session(session.id, now, now + state.session_ttl())
        .await
    {
        tracing::warn!(error = %error, "could not slide the session window");
    }

    Ok(Auth {
        team,
        scopes: scopes_for_role(membership.role),
        workspace_pin: None,
        workspaces: membership.workspace_ids.clone(),
        user: Some(user.id),
        role: Some(membership.role),
        key: None,
        session: Some(session.id),
        // A person signed in to the dashboard is operating their real accounts.
        environment: KeyEnvironment::Live,
        grant: None,
    })
}

impl FromRequestParts<AppState> for Auth {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        resolve(
            &parts.headers,
            state,
            parts.extensions.get::<ViaMcp>().is_some(),
        )
        .await
    }
}

/// A caller on the first-party surface: the session cookie and nothing else.
///
/// A separate type, not a flag on [`Auth`], so the distinction shows in a handler's signature.
/// `/api/session` mints keys, changes membership and connects accounts; a leaked key must not.
#[derive(Debug, Clone)]
pub struct SessionAuth(pub Auth);

impl std::ops::Deref for SessionAuth {
    type Target = Auth;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl FromRequestParts<AppState> for SessionAuth {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        // A request that presents a key here is refused before the cookie is read, so a script
        // that holds both cannot act as the person.
        if bearer_key(&parts.headers).is_some() {
            return Err(ApiError::Unauthorized);
        }
        resolve_session(&parts.headers, state).await.map(Self)
    }
}

/// A platform operator: a signed-in platform admin, or an API key minted by one with the `admin`
/// scope.
#[derive(Debug, Clone)]
pub struct PlatformAdmin {
    /// The operator. For a key, the admin who minted it.
    pub user: UserId,
    /// The key, when one was presented.
    pub key: Option<ApiKeyId>,
    /// The ordinary auth for the same credential.
    pub auth: Auth,
}

/// Why a credential is not a platform admin.
pub const NOT_PLATFORM_ADMIN: &str =
    "This needs a platform admin, or an API key with the `admin` scope minted by one.";

/// Resolve a platform admin from a key or a session.
pub async fn resolve_platform_admin(
    headers: &HeaderMap,
    state: &AppState,
) -> Result<PlatformAdmin, ApiError> {
    let (auth, user) = if let Some(presented) = bearer_key(headers) {
        let (auth, record) = resolve_key_record(&presented, state).await?;
        if !record.admin {
            return Err(ApiError::ForbiddenCredential(NOT_PLATFORM_ADMIN));
        }
        let creator = record
            .created_by
            .ok_or(ApiError::ForbiddenCredential(NOT_PLATFORM_ADMIN))?;
        (auth, creator)
    } else {
        let auth = resolve_session(headers, state).await?;
        let user = auth.user.ok_or(ApiError::Unauthorized)?;
        (auth, user)
    };
    let operator = state
        .store
        .find_user(user)
        .await
        .map_err(|_| ApiError::Internal)?
        .filter(|row| row.is_active() && row.is_platform_admin)
        .ok_or(ApiError::ForbiddenCredential(NOT_PLATFORM_ADMIN))?;
    Ok(PlatformAdmin {
        user: operator.id,
        key: auth.key,
        auth,
    })
}

impl FromRequestParts<AppState> for PlatformAdmin {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        resolve_platform_admin(&parts.headers, state).await
    }
}

/// Resolve whatever credential a request carries, OAuth access tokens included. For the hosted
/// MCP endpoint, which is their audience.
pub async fn resolve_any(headers: &HeaderMap, state: &AppState) -> Result<Auth, ApiError> {
    resolve(headers, state, true).await
}

/// A scope, as a type.
pub trait RequiredScope: Send + Sync + 'static {
    const SCOPE: Scope;
}

/// A caller that has been checked for one scope.
///
/// The check happens in the extractor, so a handler's signature is its permission. Dereferences to
/// the [`Auth`] inside.
#[derive(Debug, Clone)]
pub struct Scoped<M: RequiredScope> {
    pub auth: Auth,
    marker: PhantomData<M>,
}

impl<M: RequiredScope> std::ops::Deref for Scoped<M> {
    type Target = Auth;

    fn deref(&self) -> &Self::Target {
        &self.auth
    }
}

impl<M: RequiredScope> FromRequestParts<AppState> for Scoped<M> {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let via_mcp = parts.extensions.get::<ViaMcp>().is_some();
        let auth = resolve(&parts.headers, state, via_mcp).await?;
        auth.require(M::SCOPE)?;
        Ok(Self {
            auth,
            marker: PhantomData,
        })
    }
}

/// A caller that may start paid work: [`Scoped`] for one scope and, with billing on, a team with an
/// owner whose email address is verified ([`ApiError::EmailUnverified`] otherwise).
///
/// Every handler that runs a model or a render for the team's work takes it, so a handler's
/// signature says that it spends. Brand analysis is setup and does not. A server with billing off
/// never refuses: without mail, sign-up counts every address as verified.
#[derive(Debug, Clone)]
pub struct Paid<M: RequiredScope>(pub Scoped<M>);

impl<M: RequiredScope> std::ops::Deref for Paid<M> {
    type Target = Auth;

    fn deref(&self) -> &Self::Target {
        &self.0.auth
    }
}

impl<M: RequiredScope> FromRequestParts<AppState> for Paid<M> {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let scoped = Scoped::<M>::from_request_parts(parts, state).await?;
        require_verified_owner(state, scoped.team).await?;
        Ok(Self(scoped))
    }
}

/// The check behind [`Paid`], for paid work outside `/api/v1` (the session tools).
pub async fn require_verified_owner(state: &AppState, team: TeamId) -> Result<(), ApiError> {
    if has_verified_owner(state, team).await? {
        Ok(())
    } else {
        Err(ApiError::EmailUnverified)
    }
}

/// Whether paid work may start for `team`: billing is off, or an owner's address is verified.
pub async fn has_verified_owner(state: &AppState, team: TeamId) -> Result<bool, ApiError> {
    if state.billing.mode() != looptake_core::BillingMode::Plans {
        return Ok(true);
    }
    Ok(state
        .store
        .members(team)
        .await?
        .iter()
        .any(|(member, user)| {
            member.role == Role::Owner
                && user
                    .as_ref()
                    .is_some_and(|user| user.email_verified_at.is_some())
        }))
}

/// Declare the marker types. One per scope, named after it.
macro_rules! scope_markers {
    ($($name:ident => $scope:ident),+ $(,)?) => {
        $(
            #[derive(Debug, Clone, Copy)]
            pub struct $name;

            impl RequiredScope for $name {
                const SCOPE: Scope = Scope::$scope;
            }
        )+

        #[cfg(test)]
        const MARKED_SCOPES: &[Scope] = &[$(Scope::$scope),+];
    };
}

scope_markers! {
    GenerationsRead => GenerationsRead,
    GenerationsWrite => GenerationsWrite,
    PostsApprove => PostsApprove,
    PostsRead => PostsRead,
    PostsWrite => PostsWrite,
    AutomationsRead => AutomationsRead,
    AutomationsWrite => AutomationsWrite,
    InfluencersRead => InfluencersRead,
    InfluencersWrite => InfluencersWrite,
    AssetsRead => AssetsRead,
    AssetsWrite => AssetsWrite,
    ContentWrite => ContentWrite,
    AccountsRead => AccountsRead,
    AccountsWrite => AccountsWrite,
    UsageRead => UsageRead,
    WorkspacesRead => WorkspacesRead,
    WorkspacesWrite => WorkspacesWrite,
    AnalyticsRead => AnalyticsRead,
    WebhooksWrite => WebhooksWrite,
    ProvidersRead => ProvidersRead,
    ProvidersWrite => ProvidersWrite,
}

/// The refusal for a body larger than [`crate::state::MAX_BODY_BYTES`].
///
/// Its own constant so `the_transport_ceiling_names_itself` can compare its digits with the limit.
pub const OVER_THE_TRANSPORT_CEILING: &str = "The request body is larger than this API accepts. The ceiling is 2 MB for any single \
     request; send less in one call — an import, for example, takes a CSV of at most 512 KB, so \
     split the file and upload the parts.";

/// Which refusal a failed body read deserves.
///
/// A body over the transport ceiling gets a message that names the size; any other read failure
/// keeps the generic one. Decided by the rejection variant
/// (`FailedToBufferBody::LengthLimitError`), not by its text.
pub(crate) fn body_read_refusal(rejection: &axum::extract::rejection::BytesRejection) -> ApiError {
    use axum::extract::rejection::{BytesRejection, FailedToBufferBody};
    match rejection {
        BytesRejection::FailedToBufferBody(FailedToBufferBody::LengthLimitError(_)) => {
            ApiError::Invalid(OVER_THE_TRANSPORT_CEILING)
        }
        _ => ApiError::Invalid("The request body could not be read."),
    }
}

/// A JSON body that fails as `invalid_input` rather than as axum's own plain-text rejection.
///
/// The message is fixed and never echoes the body, so it cannot reflect another tenant's id.
#[derive(Debug, Clone, Copy)]
pub struct Body<T>(pub T);

impl<T> FromRequest<AppState> for Body<T>
where
    T: serde::de::DeserializeOwned,
{
    type Rejection = ApiError;

    async fn from_request(request: Request, state: &AppState) -> Result<Self, Self::Rejection> {
        let bytes = axum::body::Bytes::from_request(request, state)
            .await
            .map_err(|rejection| body_read_refusal(&rejection))?;
        // An empty body is an empty object, so a POST whose every field is optional needs no body.
        if bytes.is_empty() {
            return serde_json::from_slice(b"{}")
                .map(Self)
                .map_err(|_| ApiError::Invalid("This endpoint requires a JSON body."));
        }
        serde_json::from_slice(&bytes).map(Self).map_err(|error| {
            tracing::debug!(error = %error, "rejected a malformed body");
            body_refusal(&error)
        })
    }
}

/// The refusal for a body that is not valid, with nothing the caller sent.
pub(crate) fn body_refusal(error: &serde_json::Error) -> ApiError {
    let text = error.to_string();
    // A body read as a value first has no position.
    let at = |what: &str| match (error.line(), error.column()) {
        (0, _) => what.to_owned(),
        (line, column) => format!("{what} See line {line}, column {column}."),
    };
    if let Some(field) = missing_field(&text) {
        return ApiError::Takes(format!("The request body needs the field `{field}`."));
    }
    let takes = expected_names(&text).map(|names| format!(" It takes {names}."));
    if text.starts_with("unknown field `") {
        return ApiError::Takes(format!(
            "This body names a field this endpoint does not have. Unknown fields are refused \
             rather than ignored, so a misspelled key is a 400 instead of a request that quietly \
             does something else.{}",
            takes.unwrap_or_default()
        ));
    }
    if let (true, Some(takes)) = (text.starts_with("unknown variant `"), takes) {
        return ApiError::Takes(format!(
            "{}{takes}",
            at("A field has a value that it does not take.")
        ));
    }
    ApiError::Takes(at("The request body is not valid JSON for this endpoint."))
}

/// The refusal for a query string that is not valid, with nothing the caller sent.
fn query_refusal(text: &str) -> ApiError {
    let takes = expected_names(text).map(|names| format!(" It takes {names}."));
    ApiError::Takes(format!(
        "A query parameter is not valid for this endpoint.{}",
        takes.unwrap_or_default()
    ))
}

/// Our own names at the end of a serde message, such as "unknown field `x`, expected one of `a`,
/// `b` at line 1 column 9". What the caller sent comes before the last "expected". Anything but a
/// list of names is refused, so no other text can pass.
fn expected_names(text: &str) -> Option<&str> {
    let (_, rest) = text.rsplit_once(", expected ")?;
    let rest = rest.strip_prefix("one of ").unwrap_or(rest);
    let names = rest
        .rsplit_once(" at line ")
        .map_or(rest, |(names, _)| names);
    let plain = names
        .split(", ")
        .flat_map(|part| part.split(" or "))
        .all(is_quoted_name);
    plain.then_some(names)
}

/// The field of "missing field `x`", which is one of ours.
fn missing_field(text: &str) -> Option<&str> {
    let (name, _) = text.strip_prefix("missing field `")?.split_once('`')?;
    is_name(name).then_some(name)
}

fn is_quoted_name(part: &str) -> bool {
    part.strip_prefix('`')
        .and_then(|rest| rest.strip_suffix('`'))
        .is_some_and(is_name)
}

fn is_name(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ':' | '.'))
}

/// A query string that fails as `invalid_input`.
#[derive(Debug, Clone, Copy)]
pub struct Query<T>(pub T);

impl<T> FromRequestParts<AppState> for Query<T>
where
    T: serde::de::DeserializeOwned,
{
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        // Wraps axum's extractor so there is only one set of query coercion rules.
        axum::extract::Query::<T>::from_request_parts(parts, state)
            .await
            .map(|axum::extract::Query(value)| Self(value))
            .map_err(|error| {
                tracing::debug!(error = %error, "rejected a malformed query");
                query_refusal(&error.body_text())
            })
    }
}

/// A typed id from the path, failing as `invalid_input` rather than as axum's plain-text 400.
///
/// Parsed with the id type's own `FromStr`, the same parser the request body uses.
#[derive(Debug, Clone, Copy)]
pub struct Id<T>(pub T);

impl<T> FromRequestParts<AppState> for Id<T>
where
    T: std::str::FromStr,
{
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let axum::extract::Path(raw) =
            axum::extract::Path::<String>::from_request_parts(parts, state)
                .await
                .map_err(|_| ApiError::Invalid("The id in the path is missing."))?;
        raw.parse()
            .map(Self)
            // The value is never echoed.
            .map_err(|_| ApiError::Invalid("The id in the path is not a valid id."))
    }
}

/// The address a request came from, as the per-address rate limits count it.
///
/// Read from `X-Forwarded-For`, then `X-Real-IP`. Both are forgeable without a proxy, which is
/// acceptable only because they gate throughput, never authorization. A direct deployment must put
/// a proxy that overwrites `X-Forwarded-For` in front.
#[must_use]
pub fn client_address(headers: &HeaderMap) -> String {
    let forwarded = headers
        .get("x-forwarded-for")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(',').next())
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let real = headers
        .get("x-real-ip")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty());
    // No header shares one bucket: an unbucketed request is an unlimited one.
    forwarded.or(real).unwrap_or("unknown").to_owned()
}

/// The client address, for the per-IP limits on the unauthenticated free tools.
///
/// See [`client_address`] for what it reads and what a forged value can and cannot buy.
#[derive(Debug, Clone)]
pub struct ClientIp(pub String);

impl FromRequestParts<AppState> for ClientIp {
    type Rejection = ApiError;

    fn from_request_parts(
        parts: &mut Parts,
        _state: &AppState,
    ) -> impl Future<Output = Result<Self, Self::Rejection>> + Send {
        std::future::ready(Ok(Self(client_address(&parts.headers))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_deleted_account_authenticates_nothing_it_still_holds_a_cookie_for() {
        // `sessions` has no join to `users` and a session slides its own expiry, so without this
        // guard a deleted account kept access for as long as it kept making requests. The account
        // is closed through `IdentityStore::close_account`, the same call the route makes.
        use crate::store::IdentityStore as _;

        let harness = crate::testing::Harness::new().await;
        assert_eq!(
            harness
                .get_as_session(&harness.session, "/api/v1/me")
                .await
                .status,
            200
        );

        assert!(
            harness
                .store
                .close_account(harness.user, harness.state.clock.now())
                .await
                .expect("the closure runs"),
            "a live account closes"
        );

        for path in ["/api/v1/me", "/api/session/team", "/api/session/totp"] {
            let response = harness.get_as_session(&harness.session, path).await;
            assert_eq!(
                response.status,
                401,
                "{path} answered a deleted account: {}",
                response.body()
            );
        }
    }

    #[test]
    fn a_key_is_read_from_either_header() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            "Bearer lt_live_abc".parse().expect("header"),
        );
        assert_eq!(bearer_key(&headers).as_deref(), Some("lt_live_abc"));

        let mut headers = HeaderMap::new();
        headers.insert(API_KEY_HEADER, "lt_live_xyz".parse().expect("header"));
        assert_eq!(bearer_key(&headers).as_deref(), Some("lt_live_xyz"));
    }

    #[test]
    fn an_authorization_header_without_a_bearer_token_is_not_a_key() {
        // It must fall through to the cookie: a proxy can add `Authorization: Basic …`.
        let mut headers = HeaderMap::new();
        headers.insert(header::AUTHORIZATION, "Basic abc".parse().expect("header"));
        assert_eq!(bearer_key(&headers), None);

        let mut headers = HeaderMap::new();
        headers.insert(header::AUTHORIZATION, "Bearer   ".parse().expect("header"));
        assert_eq!(bearer_key(&headers), None);
    }

    #[test]
    fn every_scope_has_a_marker_type() {
        // A scope with no marker cannot be required by any route. This test notices a new scope.
        for scope in Scope::ALL {
            assert!(
                MARKED_SCOPES.contains(scope),
                "`{}` has no marker type in extract.rs",
                scope.as_str()
            );
        }
        assert_eq!(MARKED_SCOPES.len(), Scope::ALL.len());
    }

    #[test]
    fn a_member_cannot_launch_an_automation_and_an_admin_can() {
        // The role copy in `TeamSettings.tsx`, as an assertion.
        let member = scopes_for_role(Role::Editor);
        assert!(!member.allows(Scope::AutomationsWrite));
        assert!(member.allows(Scope::PostsWrite));
        assert!(member.allows(Scope::GenerationsWrite));

        for role in [Role::Admin, Role::Owner] {
            assert!(scopes_for_role(role).allows(Scope::AutomationsWrite));
        }
    }

    #[test]
    fn a_reviewer_approves_and_cannot_publish_and_a_contributor_is_the_other_way_round() {
        // "Approve but not publish" and "create but not approve".
        let reviewer = scopes_for_role(Role::Reviewer);
        assert!(reviewer.allows(Scope::PostsApprove));
        assert!(!reviewer.allows(Scope::PostsWrite));
        assert!(!reviewer.allows(Scope::GenerationsWrite));
        assert!(!reviewer.allows(Scope::ContentWrite));
        assert!(!reviewer.allows(Scope::AutomationsWrite));
        assert!(!reviewer.allows(Scope::InfluencersWrite));
        assert!(!reviewer.allows(Scope::AssetsWrite));
        assert!(!reviewer.allows(Scope::WorkspacesWrite));
        assert!(!reviewer.allows(Scope::WebhooksWrite));
        // Reading is the point of the seat: you cannot review what you cannot see.
        assert!(reviewer.allows(Scope::PostsRead));
        assert!(reviewer.allows(Scope::GenerationsRead));

        let contributor = scopes_for_role(Role::Contributor);
        assert!(contributor.allows(Scope::PostsWrite));
        assert!(contributor.allows(Scope::GenerationsWrite));
        assert!(!contributor.allows(Scope::PostsApprove));
        assert!(!contributor.allows(Scope::AutomationsWrite));

        // And nobody below admin can clear their own work.
        for role in [Role::Editor, Role::Contributor] {
            assert!(!scopes_for_role(role).allows(Scope::PostsApprove), "{role}");
        }
        for role in [Role::Owner, Role::Admin] {
            assert!(scopes_for_role(role).allows(Scope::PostsApprove), "{role}");
        }
    }

    #[test]
    fn a_client_reads_and_decides_and_cannot_generate_or_publish() {
        let client = scopes_for_role(Role::Client);
        assert!(client.allows(Scope::PostsRead));
        assert!(client.allows(Scope::PostsApprove));
        for scope in Scope::ALL.iter().copied().filter(|scope| scope.is_write()) {
            assert_eq!(
                client.allows(scope),
                scope == Scope::PostsApprove,
                "{}",
                scope.as_str()
            );
        }
    }

    #[test]
    fn an_assigned_member_cannot_reach_another_workspace() {
        let mine = WorkspaceId::from_uuid(uuid::Uuid::from_u128(1));
        let other = WorkspaceId::from_uuid(uuid::Uuid::from_u128(2));
        let auth = Auth {
            team: TeamId::from_uuid(uuid::Uuid::nil()),
            scopes: scopes_for_role(Role::Client),
            workspace_pin: None,
            workspaces: Some(vec![mine]),
            user: Some(UserId::from_uuid(uuid::Uuid::nil())),
            role: Some(Role::Client),
            key: None,
            session: None,
            environment: KeyEnvironment::Live,
            grant: None,
        };
        assert_eq!(auth.resolve_workspace(Some(mine)), Ok(Some(mine)));
        assert_eq!(auth.resolve_workspace(Some(other)), Err(ApiError::NotFound));
        assert_eq!(auth.may_reach(other), Err(ApiError::NotFound));
        assert_eq!(
            auth.require_role(Role::Editor),
            Err(ApiError::ForbiddenRole)
        );
    }

    #[test]
    fn the_narrow_seats_satisfy_no_administrative_check() {
        // `rank` orders administrative authority only, so a reviewer must not satisfy
        // `require_role(Member)`.
        let base = Auth {
            team: TeamId::from_uuid(uuid::Uuid::nil()),
            scopes: ScopeSet::all(),
            workspace_pin: None,
            workspaces: None,
            user: Some(UserId::from_uuid(uuid::Uuid::nil())),
            role: Some(Role::Reviewer),
            key: None,
            session: None,
            environment: KeyEnvironment::Live,
            grant: None,
        };
        for role in [Role::Reviewer, Role::Contributor, Role::Client] {
            let auth = Auth {
                role: Some(role),
                ..base.clone()
            };
            assert_eq!(auth.require_role(Role::Admin), Err(ApiError::ForbiddenRole));
            assert_eq!(auth.require_role(Role::Owner), Err(ApiError::ForbiddenRole));
            assert_eq!(
                auth.require_role(Role::Editor),
                Err(ApiError::ForbiddenRole),
                "{role} is a narrower seat, not a junior member"
            );
        }
    }

    #[test]
    fn roles_are_ordered_and_a_key_has_none() {
        let owner = Auth {
            team: TeamId::from_uuid(uuid::Uuid::nil()),
            scopes: ScopeSet::all(),
            workspace_pin: None,
            workspaces: None,
            user: Some(UserId::from_uuid(uuid::Uuid::nil())),
            role: Some(Role::Owner),
            key: None,
            session: None,
            environment: KeyEnvironment::Live,
            grant: None,
        };
        assert!(owner.require_role(Role::Admin).is_ok());
        assert!(owner.require_role(Role::Owner).is_ok());

        // An admin is not an owner. This is the billing boundary; `/api/session/keys` and the
        // owner-demotion guard in `team.rs` also rest on it.
        let admin = Auth {
            role: Some(Role::Admin),
            ..owner.clone()
        };
        assert!(admin.require_role(Role::Admin).is_ok());
        assert_eq!(
            admin.require_role(Role::Owner),
            Err(ApiError::ForbiddenRole)
        );

        let member = Auth {
            role: Some(Role::Editor),
            ..owner.clone()
        };
        assert_eq!(
            member.require_role(Role::Admin),
            Err(ApiError::ForbiddenRole)
        );
        assert_eq!(
            member.require_role(Role::Owner),
            Err(ApiError::ForbiddenRole)
        );

        // A key is not a person and can never satisfy a role check, whatever scopes it carries.
        let key = Auth {
            role: None,
            user: None,
            key: Some(ApiKeyId::from_uuid(uuid::Uuid::nil())),
            ..owner
        };
        assert_eq!(key.require_role(Role::Editor), Err(ApiError::ForbiddenRole));
    }

    #[test]
    fn a_pinned_key_cannot_name_another_workspace() {
        let pin = WorkspaceId::from_uuid(uuid::Uuid::from_u128(1));
        let other = WorkspaceId::from_uuid(uuid::Uuid::from_u128(2));
        let auth = Auth {
            team: TeamId::from_uuid(uuid::Uuid::nil()),
            scopes: ScopeSet::all(),
            workspace_pin: Some(pin),
            workspaces: None,
            user: None,
            role: None,
            key: None,
            session: None,
            environment: KeyEnvironment::Live,
            grant: None,
        };
        // Not-found rather than forbidden, for the same reason another team's row is: the
        // difference would confirm the id exists.
        assert_eq!(auth.resolve_workspace(Some(other)), Err(ApiError::NotFound));
        assert_eq!(auth.resolve_workspace(Some(pin)), Ok(Some(pin)));
        assert_eq!(auth.resolve_workspace(None), Ok(Some(pin)));
    }

    #[test]
    fn two_keys_on_one_team_are_throttled_separately() {
        // The window is per key: two CI jobs on one team must not throttle each other.
        let team = TeamId::from_uuid(uuid::Uuid::nil());
        let first = Auth {
            team,
            scopes: ScopeSet::all(),
            workspace_pin: None,
            workspaces: None,
            user: None,
            role: None,
            key: Some(ApiKeyId::from_uuid(uuid::Uuid::from_u128(1))),
            session: None,
            environment: KeyEnvironment::Live,
            grant: None,
        };
        let second = Auth {
            key: Some(ApiKeyId::from_uuid(uuid::Uuid::from_u128(2))),
            ..first.clone()
        };
        assert_ne!(first.limit_key(), second.limit_key());
    }

    /// One route of each kind of paid work, with a body the guard never reads.
    const PAID: &[&str] = &[
        "/api/v1/lab/runs",
        "/api/v1/lab/chains",
        "/api/v1/apps/ugc-ad/runs",
        "/api/v1/productions/00000000-0000-4000-8000-000000000001/stages/script/run",
        "/api/v1/videos",
        "/api/v1/content/character-swap",
        "/api/v1/generations",
        "/api/v1/lab/brief",
        "/api/v1/lab/advise",
        "/api/v1/lab/compose",
        "/api/v1/looks/from-image",
        "/api/v1/elements/from-prompt",
        "/api/v1/elements/from-photos",
        "/api/v1/elements/from-script",
        "/api/v1/elements/from-product",
        "/api/v1/elements/from-builder",
        "/api/v1/elements/00000000-0000-4000-8000-000000000002/sheet",
        "/api/v1/elements/00000000-0000-4000-8000-000000000002/voice/preview",
        "/api/v1/elements/00000000-0000-4000-8000-000000000002/check",
    ];

    #[tokio::test]
    async fn with_billing_on_an_unverified_owner_starts_no_paid_work() {
        // A harness per path: the paths share rate-limit windows that a loop would empty.
        for path in PAID {
            let harness = crate::testing::Harness::new().await;
            harness.store.unverify_email(harness.user);
            for reply in [
                harness.post(path, serde_json::json!({})).await,
                harness
                    .post_as_session(&harness.session, path, serde_json::json!({}))
                    .await,
            ] {
                assert_eq!(reply.status, 403, "{path}: {}", reply.text());
                assert_eq!(reply.error_type().as_deref(), Some("email_unverified"));
                assert!(reply.message().contains("Verify"), "{}", reply.message());
            }
        }
        let harness = crate::testing::Harness::new().await;
        harness.store.unverify_email(harness.user);
        let tool = harness
            .post_as_session(
                &harness.session,
                "/api/session/tools/stat-video",
                serde_json::json!({ "prompt": "Three stats" }),
            )
            .await;
        assert_eq!(tool.error_type().as_deref(), Some("email_unverified"));
        // Reading is not paid work.
        assert_eq!(harness.get("/api/v1/lab/runs").await.status, 200);
    }

    #[tokio::test]
    async fn a_verified_owner_or_billing_off_passes_the_guard() {
        for path in PAID {
            let verified = crate::testing::Harness::new().await;
            let unbilled = crate::testing::Harness::new().await.with_billing_off();
            unbilled.store.unverify_email(unbilled.user);
            for harness in [verified, unbilled] {
                let reply = harness.post(path, serde_json::json!({})).await;
                assert_ne!(reply.status, 403, "{path}: {}", reply.text());
                assert_ne!(reply.status, 429, "{path}: {}", reply.text());
            }
        }
    }

    /// The answer names what the endpoint takes and nothing the caller sent.
    #[test]
    fn a_body_that_does_not_fit_names_our_fields_only() {
        #[derive(Debug, serde::Deserialize)]
        #[serde(rename_all = "camelCase", deny_unknown_fields)]
        #[allow(dead_code)]
        struct Post {
            prompt: String,
            size: Option<Size>,
        }
        #[derive(Debug, serde::Deserialize)]
        #[serde(rename_all = "kebab-case")]
        enum Size {
            Small,
            VeryLarge,
        }
        let refusal = |body: &str| {
            let error = serde_json::from_str::<Post>(body).expect_err("a refusal");
            super::body_refusal(&error).render().message
        };

        let unknown = refusal(r#"{"prompt":"x","secret-word":1}"#);
        assert!(
            unknown.contains("a field this endpoint does not have")
                && unknown.ends_with("It takes `prompt` or `size`."),
            "{unknown}"
        );
        assert_eq!(
            refusal("{}"),
            "The request body needs the field `prompt`.",
            "a missing field"
        );
        let value = refusal(r#"{"prompt":"x","size":"secret-word"}"#);
        assert!(value.contains("`small` or `very-large`"), "{value}");
        let syntax = refusal(r#"{"prompt": secret-word}"#);
        assert!(syntax.contains("line 1, column 12"), "{syntax}");
        let kind = refusal(r#"{"prompt":7}"#);
        for message in [&unknown, &value, &syntax, &kind] {
            assert!(!message.contains("secret-word"), "{message}");
        }
        // Text of the caller that looks like a list of names is refused as one.
        let trap = refusal(r#"{"prompt":"x","size":{", expected `a b":1}}"#);
        assert!(!trap.contains("a b"), "{trap}");

        assert_eq!(
            super::query_refusal("unknown field `x`, expected one of `page`, `limit`")
                .render()
                .message,
            "A query parameter is not valid for this endpoint. It takes `page`, `limit`."
        );
    }
}
