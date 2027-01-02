//! `/providers`: the AI providers this instance and this team run models on.
//!
//! Two owners. The instance's connections serve every team; only a platform admin changes them
//! (`"scope": "instance"`). A team's connections are its own keys: they run that team's jobs
//! first, and the provider bills the team. Keys are write-only: a reply shows the last four
//! characters. Every change reloads this process's router at once; the other processes reload
//! on the database notice.

use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use looptake_core::catalog::{Catalog, CatalogModel, ModelKind, ModelPrice, PriceUnit, Rates};
use looptake_core::providers::{CUSTOM_MODEL_PREFIX, KeyRule};
use looptake_core::{
    Capability, ConnectionId, ConnectionRecord, ConnectionScope, ConnectionSource,
    CustomModelRecord, ModelRole, ProviderKind, RouteRecord,
};
use looptake_db::providers::ConnectionRow;
use serde_json::{Value, json};

use crate::envelope::{created, ok};
use crate::error::ApiError;
use crate::extract::{Auth, Body, Query, Scoped, resolve_platform_admin};
use crate::state::AppState;

const MAX_LABEL: usize = 80;
const MAX_KEY: usize = 4_000;
const MAX_URL: usize = 500;
const MAX_UPSTREAM: usize = 300;
/// A workflow template's ceiling, in bytes of JSON.
const MAX_TEMPLATE_BYTES: usize = 512 * 1024;

/// Which connections a call is about.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Owner {
    /// The caller's team.
    #[default]
    Team,
    /// The instance. A platform admin only.
    Instance,
}

/// The owner a call acts for, after the access checks: a platform admin for the instance.
async fn owner(
    state: &AppState,
    headers: &HeaderMap,
    auth: &Auth,
    owner: Owner,
) -> Result<ConnectionScope, ApiError> {
    match owner {
        Owner::Team => Ok(ConnectionScope::Team(auth.team)),
        Owner::Instance => {
            resolve_platform_admin(headers, state).await?;
            Ok(ConnectionScope::Instance)
        }
    }
}

/// Rebuild this process's router from storage.
async fn reload(state: &AppState) -> Result<(), ApiError> {
    let config = state.store.provider_config().await?;
    state.router.load(&config);
    Ok(())
}

fn kind_view(kind: ProviderKind) -> Value {
    json!({
        "kind": kind.as_str(),
        "label": kind.label(),
        "defaultBaseUrl": kind.default_base_url(),
        "keyRequired": kind.key_rule() == KeyRule::Required,
        "runsLocally": kind.runs_locally(),
        "keyUrl": kind.key_url(),
        "capabilities": kind.capabilities().iter().map(|cap| cap.as_str()).collect::<Vec<_>>(),
    })
}

fn connection_view(state: &AppState, row: &ConnectionRow) -> Value {
    let record = &row.record;
    let models = Catalog::get()
        .models
        .iter()
        .filter(|model| {
            state
                .router
                .routes(&model.id, record.scope.team())
                .iter()
                .any(|route| route.connection.id == record.id)
        })
        .count();
    json!({
        "id": record.id,
        "scope": if record.scope.team().is_some() { "team" } else { "instance" },
        "kind": record.kind.as_str(),
        "label": record.label,
        "baseUrl": record.base_url,
        "keyHint": record.key_hint,
        "settings": record.settings,
        "enabled": record.enabled,
        "position": record.position,
        "source": record.source.as_str(),
        "checkedAt": row.checked_at,
        "checkError": row.check_error,
        "problem": state.router.problems().get(&record.id),
        "models": models,
    })
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ListQuery {
    pub scope: Option<Owner>,
}

/// `GET /providers`: the kinds that can be added, the connections, and the default models.
pub async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
    auth: Scoped<crate::extract::ProvidersRead>,
    Query(query): Query<ListQuery>,
) -> Result<Response, ApiError> {
    let owner = owner(&state, &headers, &auth, query.scope.unwrap_or_default()).await?;
    let rows = state.store.provider_connections(owner).await?;
    let team = owner.team();
    let defaults: Vec<Value> = ModelRole::ALL
        .iter()
        .map(|role| {
            json!({
                "role": role.as_str(),
                "model": state.router.model_for(*role, team),
            })
        })
        .collect();
    Ok(ok(json!({
        "scope": if team.is_some() { "team" } else { "instance" },
        "kinds": ProviderKind::ALL.iter().map(|kind| kind_view(*kind)).collect::<Vec<_>>(),
        "connections": rows.iter().map(|row| connection_view(&state, row)).collect::<Vec<_>>(),
        "defaults": defaults,
    })))
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Create {
    pub scope: Option<Owner>,
    pub kind: Option<String>,
    pub label: Option<String>,
    pub base_url: Option<String>,
    pub key: Option<String>,
    pub settings: Option<Value>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Update {
    pub label: Option<String>,
    pub base_url: Option<String>,
    pub key: Option<String>,
    pub settings: Option<Value>,
    pub enabled: Option<bool>,
    pub position: Option<i32>,
}

fn label(raw: &str) -> Result<String, ApiError> {
    let label = raw.trim();
    if label.is_empty() || label.chars().count() > MAX_LABEL {
        return Err(ApiError::Invalid("`label` must be 1 to 80 characters."));
    }
    Ok(label.to_owned())
}

/// A base URL an admin may set: http(s), no credentials in it, no query. Local addresses are
/// fine for an instance connection: a ComfyUI or Ollama server is often on the same network.
fn base_url(raw: &str) -> Result<String, ApiError> {
    let trimmed = raw.trim().trim_end_matches('/');
    let parsed = url::Url::parse(trimmed)
        .map_err(|_| ApiError::Invalid("`baseUrl` must be an http or https URL."))?;
    if !matches!(parsed.scheme(), "http" | "https")
        || parsed.host_str().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || trimmed.len() > MAX_URL
    {
        return Err(ApiError::Invalid(
            "`baseUrl` must be an http or https URL with no user, password or query.",
        ));
    }
    Ok(trimmed.to_owned())
}

fn settings(raw: Option<Value>) -> Result<Value, ApiError> {
    match raw {
        None => Ok(json!({})),
        Some(value @ Value::Object(_)) if value.to_string().len() <= 16 * 1024 => Ok(value),
        Some(_) => Err(ApiError::Invalid(
            "`settings` must be an object under 16 KB.",
        )),
    }
}

fn seal(state: &AppState, record: &mut ConnectionRecord, key: &str) -> Result<(), ApiError> {
    let key = key.trim();
    if key.is_empty() || key.len() > MAX_KEY || key.chars().any(char::is_whitespace) {
        return Err(ApiError::Invalid("`key` must be one line with no spaces."));
    }
    record.secret_sealed = Some(
        state
            .sealer
            .seal_for(
                key,
                crate::crypto::SealPurpose::ProviderSecret,
                record.id.as_uuid().as_bytes(),
                state.entropy.as_ref(),
            )
            .map_err(|_| ApiError::Internal)?,
    );
    record.key_hint = Some(looptake_providers::gateway::key_hint(key));
    Ok(())
}

/// The checks every connection passes, new or changed: a team connection names no address of
/// its own, and a kind that needs a key or an address has one.
fn validate(record: &ConnectionRecord) -> Result<(), ApiError> {
    if record.scope.team().is_some() && record.kind.runs_locally() {
        return Err(ApiError::Invalid(
            "A team can add only hosted providers. An instance admin adds a local server.",
        ));
    }
    if record.scope.team().is_some() && record.base_url.is_some() {
        return Err(ApiError::Invalid(
            "A team connection uses the provider's own address; `baseUrl` is for the instance.",
        ));
    }
    if record.kind.default_base_url().is_none() && record.base_url.is_none() {
        return Err(ApiError::Invalid("This kind needs a `baseUrl`."));
    }
    if record.kind.key_rule() == KeyRule::Required && record.secret_sealed.is_none() {
        return Err(ApiError::Invalid("This kind needs a `key`."));
    }
    looptake_providers::gateway::check_settings(record.kind, &record.settings)
        .map_err(ApiError::Invalid)
}

/// `POST /providers`: add a connection, then test it.
pub async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    auth: Scoped<crate::extract::ProvidersWrite>,
    Body(body): Body<Create>,
) -> Result<Response, ApiError> {
    let scope = owner(&state, &headers, &auth, body.scope.unwrap_or_default()).await?;
    let kind: ProviderKind = body
        .kind
        .as_deref()
        .unwrap_or_default()
        .parse()
        .map_err(|_| {
            ApiError::Invalid("`kind` is not a provider kind. See `kinds` in GET /providers.")
        })?;
    let existing = state.store.provider_connections(scope).await?;
    let mut record = ConnectionRecord {
        id: ConnectionId::from_uuid(looptake_core::uuid_v4(state.entropy.as_ref())),
        scope,
        kind,
        label: label(body.label.as_deref().unwrap_or(kind.label()))?,
        base_url: body.base_url.as_deref().map(base_url).transpose()?,
        secret_sealed: None,
        key_hint: None,
        settings: settings(body.settings)?,
        enabled: true,
        position: existing
            .iter()
            .map(|row| row.record.position + 1)
            .max()
            .unwrap_or(0),
        source: ConnectionSource::Settings,
    };
    if let Some(key) = body.key.as_deref() {
        seal(&state, &mut record, key)?;
    }
    validate(&record)?;
    state
        .store
        .save_provider_connection(&record)
        .await
        .map_err(|error| match error {
            looptake_db::DbError::Conflict { .. } => {
                ApiError::Conflict("A connection with this label exists. Choose another label.")
            }
            other => other.into(),
        })?;
    reload(&state).await?;
    let row = check_and_record(&state, &record).await?;
    Ok(created(connection_view(&state, &row)))
}

/// Run the connection's check and store the result.
async fn check_and_record(
    state: &AppState,
    record: &ConnectionRecord,
) -> Result<ConnectionRow, ApiError> {
    let error = state
        .router
        .check(record)
        .await
        .err()
        .map(|error| error.to_string());
    let at = state.clock.now();
    state
        .store
        .record_provider_check(record.scope, record.id, at, error.as_deref())
        .await?;
    Ok(ConnectionRow {
        record: record.clone(),
        checked_at: Some(at),
        check_error: error,
    })
}

/// The connection `id` of `scope`, or a not-found.
async fn found(
    state: &AppState,
    scope: ConnectionScope,
    id: ConnectionId,
) -> Result<ConnectionRow, ApiError> {
    state
        .store
        .provider_connections(scope)
        .await?
        .into_iter()
        .find(|row| row.record.id == id)
        .ok_or(ApiError::NotFound)
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScopeQuery {
    pub scope: Option<Owner>,
}

/// `PATCH /providers/{id}`: change a connection. A connection from the environment changes only
/// in the environment.
pub async fn update(
    State(state): State<AppState>,
    headers: HeaderMap,
    auth: Scoped<crate::extract::ProvidersWrite>,
    Path(id): Path<ConnectionId>,
    Query(query): Query<ScopeQuery>,
    Body(body): Body<Update>,
) -> Result<Response, ApiError> {
    let scope = owner(&state, &headers, &auth, query.scope.unwrap_or_default()).await?;
    let mut record = found(&state, scope, id).await?.record;
    if record.source == ConnectionSource::Environment {
        return Err(ApiError::Conflict(
            "This connection comes from the environment. Change LOOPTAKE_OPENROUTER_API_KEY instead.",
        ));
    }
    if let Some(raw) = body.label.as_deref() {
        record.label = label(raw)?;
    }
    if let Some(raw) = body.base_url.as_deref() {
        record.base_url = (!raw.trim().is_empty())
            .then(|| base_url(raw))
            .transpose()?;
    }
    if let Some(key) = body.key.as_deref() {
        seal(&state, &mut record, key)?;
    }
    if let Some(raw) = body.settings {
        record.settings = settings(Some(raw))?;
    }
    if let Some(enabled) = body.enabled {
        record.enabled = enabled;
    }
    if let Some(position) = body.position {
        record.position = position.clamp(0, 10_000);
    }
    validate(&record)?;
    state.store.save_provider_connection(&record).await?;
    reload(&state).await?;
    let row = found(&state, scope, id).await?;
    Ok(ok(connection_view(&state, &row)))
}

/// `DELETE /providers/{id}`: remove a connection, its routes and the models added on it.
pub async fn delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    auth: Scoped<crate::extract::ProvidersWrite>,
    Path(id): Path<ConnectionId>,
    Query(query): Query<ScopeQuery>,
) -> Result<Response, ApiError> {
    let scope = owner(&state, &headers, &auth, query.scope.unwrap_or_default()).await?;
    if found(&state, scope, id).await?.record.source == ConnectionSource::Environment {
        return Err(ApiError::Conflict(
            "This connection comes from the environment. Unset LOOPTAKE_OPENROUTER_API_KEY instead.",
        ));
    }
    if !state.store.delete_provider_connection(scope, id).await? {
        return Err(ApiError::NotFound);
    }
    reload(&state).await?;
    Ok(ok(json!({ "id": id, "deleted": true })))
}

/// `POST /providers/{id}/test`: one cheap authenticated call to the provider.
pub async fn test(
    State(state): State<AppState>,
    headers: HeaderMap,
    auth: Scoped<crate::extract::ProvidersWrite>,
    Path(id): Path<ConnectionId>,
    Query(query): Query<ScopeQuery>,
) -> Result<Response, ApiError> {
    let scope = owner(&state, &headers, &auth, query.scope.unwrap_or_default()).await?;
    let record = found(&state, scope, id).await?.record;
    let row = check_and_record(&state, &record).await?;
    Ok(ok(json!({
        "id": id,
        "ok": row.check_error.is_none(),
        "error": row.check_error,
        "checkedAt": row.checked_at,
    })))
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RoutesQuery {
    pub model: Option<String>,
    pub scope: Option<Owner>,
}

fn route_view(choice: &looptake_providers::gateway::RouteChoice) -> Value {
    json!({
        "connectionId": choice.connection.id,
        "label": choice.connection.label,
        "kind": choice.connection.kind.as_str(),
        "scope": if choice.connection.team_owned() { "team" } else { "instance" },
        "upstream": choice.upstream,
        "enabled": choice.enabled,
        "listed": choice.listed,
    })
}

/// `GET /providers/routes?model=`: every connection that can run the model, in the order they
/// are tried.
pub async fn routes(
    State(state): State<AppState>,
    headers: HeaderMap,
    auth: Scoped<crate::extract::ProvidersRead>,
    Query(query): Query<RoutesQuery>,
) -> Result<Response, ApiError> {
    let scope = owner(&state, &headers, &auth, query.scope.unwrap_or_default()).await?;
    let model = query
        .model
        .as_deref()
        .filter(|model| state.router.model(model).is_some())
        .ok_or(ApiError::Invalid(
            "`model` must be a model id from GET /models.",
        ))?;
    let table = state.router.route_table(model, scope.team());
    Ok(ok(json!({
        "model": model,
        "available": state.router.available(model, scope.team()),
        "routes": table.iter().map(route_view).collect::<Vec<_>>(),
    })))
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetRoutes {
    pub scope: Option<Owner>,
    pub model: Option<String>,
    pub routes: Option<Vec<RouteInput>>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RouteInput {
    pub connection_id: ConnectionId,
    pub enabled: Option<bool>,
    pub upstream: Option<String>,
}

/// `POST /providers/routes`: the order a model's connections are tried in, which are on, and the
/// provider's id for the model on each. Lists only the caller's own connections.
pub async fn set_routes(
    State(state): State<AppState>,
    headers: HeaderMap,
    auth: Scoped<crate::extract::ProvidersWrite>,
    Body(body): Body<SetRoutes>,
) -> Result<Response, ApiError> {
    let scope = owner(&state, &headers, &auth, body.scope.unwrap_or_default()).await?;
    let model = body
        .model
        .as_deref()
        .filter(|model| state.router.model(model).is_some())
        .ok_or(ApiError::Invalid(
            "`model` must be a model id from GET /models.",
        ))?
        .to_owned();
    let owned: Vec<ConnectionId> = state
        .store
        .provider_connections(scope)
        .await?
        .iter()
        .map(|row| row.record.id)
        .collect();
    let inputs = body.routes.unwrap_or_default();
    // Each route names another owned connection, so there are never more than these.
    let mut records = Vec::with_capacity(owned.len());
    for (index, input) in inputs.iter().enumerate() {
        if !owned.contains(&input.connection_id) {
            return Err(ApiError::Invalid(
                "`routes` names a connection that is not yours.",
            ));
        }
        if records
            .iter()
            .any(|route: &RouteRecord| route.connection_id == input.connection_id)
        {
            return Err(ApiError::Invalid("`routes` names a connection twice."));
        }
        let upstream = input
            .upstream
            .as_deref()
            .map(str::trim)
            .filter(|upstream| !upstream.is_empty());
        if upstream.is_some_and(|upstream| upstream.len() > MAX_UPSTREAM) {
            return Err(ApiError::Invalid(
                "`upstream` is longer than 300 characters.",
            ));
        }
        records.push(RouteRecord {
            model_id: model.clone(),
            connection_id: input.connection_id,
            priority: i32::try_from(index).unwrap_or(i32::MAX),
            upstream: upstream.map(str::to_owned),
            enabled: input.enabled.unwrap_or(true),
        });
    }
    state
        .store
        .set_model_routes(scope, &model, &owned, &records)
        .await?;
    reload(&state).await?;
    let table = state.router.route_table(&model, scope.team());
    Ok(ok(json!({
        "model": model,
        "available": state.router.available(&model, scope.team()),
        "routes": table.iter().map(route_view).collect::<Vec<_>>(),
    })))
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetDefault {
    pub role: Option<String>,
    /// `null` returns the role to the automatic choice.
    pub model: Option<String>,
}

/// `POST /providers/defaults`: the instance's model for a role. A platform admin only.
pub async fn set_default(
    State(state): State<AppState>,
    headers: HeaderMap,
    _auth: Scoped<crate::extract::ProvidersWrite>,
    Body(body): Body<SetDefault>,
) -> Result<Response, ApiError> {
    resolve_platform_admin(&headers, &state).await?;
    let role: ModelRole = body
        .role
        .as_deref()
        .unwrap_or_default()
        .parse()
        .map_err(|_| ApiError::Invalid("`role` is not a model role."))?;
    let model = body
        .model
        .as_deref()
        .map(str::trim)
        .filter(|model| !model.is_empty());
    if let Some(model) = model {
        let fits = match role.kinds() {
            Some(kinds) => state
                .router
                .model(model)
                .is_some_and(|found| kinds.contains(&found.kind)),
            None => model.len() <= 200 && !model.chars().any(char::is_whitespace),
        };
        if !fits {
            return Err(ApiError::Invalid(
                "`model` is not a model of the kind this role needs.",
            ));
        }
    }
    state.store.set_model_default(role, model).await?;
    reload(&state).await?;
    Ok(ok(json!({
        "role": role.as_str(),
        "chosen": model,
        "model": state.router.model_for(role, None),
    })))
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AddModel {
    pub scope: Option<Owner>,
    /// `custom/<slug>` is the model's id.
    pub slug: Option<String>,
    pub name: Option<String>,
    pub kind: Option<String>,
    /// The provider's id for it: a model name, an endpoint.
    pub upstream: Option<String>,
    /// A ComfyUI workflow template.
    pub template: Option<Value>,
    pub inputs: Option<Vec<String>>,
    pub aspect_ratios: Option<Vec<String>>,
    pub durations: Option<Vec<u32>>,
    pub voices: Option<Vec<String>>,
    /// USD per unit (image, second, 1,000 characters, minute, track). 0 for a free local model.
    pub price_usd: Option<f64>,
}

/// The unit a custom model of `kind` is priced in.
const fn unit_of(kind: ModelKind) -> PriceUnit {
    match kind {
        ModelKind::Image => PriceUnit::Image,
        ModelKind::Speech => PriceUnit::ThousandCharacters,
        ModelKind::Transcription => PriceUnit::Minute,
        ModelKind::Music => PriceUnit::Track,
        ModelKind::Video | ModelKind::Edit | ModelKind::Avatar | ModelKind::Upscale => {
            PriceUnit::Second
        }
    }
}

/// `POST /providers/{id}/models`: run a provider's own model (a local chat or speech model, a
/// ComfyUI workflow) as a model of the catalog.
pub async fn add_model(
    State(state): State<AppState>,
    headers: HeaderMap,
    auth: Scoped<crate::extract::ProvidersWrite>,
    Path(id): Path<ConnectionId>,
    Body(body): Body<AddModel>,
) -> Result<Response, ApiError> {
    let scope = owner(&state, &headers, &auth, body.scope.unwrap_or_default()).await?;
    let connection = found(&state, scope, id).await?.record;
    let slug = body
        .slug
        .as_deref()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let valid_slug = !slug.is_empty()
        && slug.len() <= 80
        && slug
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && slug
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if !valid_slug {
        return Err(ApiError::Invalid(
            "`slug` must be 1 to 80 lowercase letters, digits, dots, dashes or underscores.",
        ));
    }
    let kind: ModelKind = body
        .kind
        .as_deref()
        .unwrap_or_default()
        .parse()
        .map_err(|_| {
            ApiError::Invalid("`kind` must be a model kind such as image, video or speech.")
        })?;
    if !connection.kind.serves(Capability::of(kind)) {
        return Err(ApiError::Invalid(
            "This connection's provider cannot run a model of this kind.",
        ));
    }
    let upstream = body.upstream.as_deref().map_or("", str::trim);
    if upstream.is_empty() || upstream.len() > MAX_UPSTREAM {
        return Err(ApiError::Invalid(
            "`upstream` must be the provider's id for the model.",
        ));
    }
    let template = match body.template {
        Some(template @ Value::Object(_)) if template.to_string().len() <= MAX_TEMPLATE_BYTES => {
            looptake_providers::gateway::check_template(&template).map_err(ApiError::Invalid)?;
            Some(template)
        }
        Some(_) => {
            return Err(ApiError::Invalid(
                "`template` must be an object under 512 KB.",
            ));
        }
        None if connection.kind == ProviderKind::ComfyUi => {
            return Err(ApiError::Invalid(
                "A ComfyUI model needs a workflow `template`.",
            ));
        }
        None => None,
    };
    let price = body.price_usd.unwrap_or(0.0);
    if !price.is_finite() || !(0.0..=100.0).contains(&price) {
        return Err(ApiError::Invalid("`priceUsd` must be from 0 to 100."));
    }
    let name = body
        .name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(&slug);
    let model = CatalogModel {
        id: format!("{CUSTOM_MODEL_PREFIX}{slug}"),
        name: name.chars().take(80).collect(),
        lab: connection.label.clone(),
        kind,
        inputs: body.inputs.unwrap_or_else(|| vec!["text".to_owned()]),
        resolutions: Vec::new(),
        aspect_ratios: body.aspect_ratios.unwrap_or_default(),
        durations: body.durations.unwrap_or_default(),
        audio: false,
        max_references: 0,
        max_images: None,
        params: Vec::new(),
        qualities: None,
        price: ModelPrice {
            unit: unit_of(kind),
            rates: serde_json::from_value::<Rates>(json!({ "*": price }))
                .map_err(|_| ApiError::Internal)?,
            audio_rates: None,
            estimate: false,
            tier_param: None,
            minimum_usd: None,
            image_input_usd: None,
        },
        draft: None,
        tags: vec!["custom".to_owned()],
        best_for: None,
        featured: false,
        voices: body.voices,
        formats: None,
        voice_cloning: false,
        multi_speaker: false,
    };
    let record = CustomModelRecord {
        connection_id: connection.id,
        model,
        upstream: upstream.to_owned(),
        template,
    };
    state
        .store
        .save_custom_model(scope, &record)
        .await
        .map_err(|error| match error {
            looptake_db::DbError::NotFound => {
                ApiError::Conflict("Another connection already has a model with this slug.")
            }
            other => other.into(),
        })?;
    reload(&state).await?;
    Ok(created(json!({
        "id": record.model.id,
        "connectionId": connection.id,
        "upstream": record.upstream,
        "model": record.model,
    })))
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelQuery {
    pub model: Option<String>,
    pub scope: Option<Owner>,
}

/// `DELETE /providers/models?model=custom/...`: remove a model added on one of the caller's
/// connections.
pub async fn delete_model(
    State(state): State<AppState>,
    headers: HeaderMap,
    auth: Scoped<crate::extract::ProvidersWrite>,
    Query(query): Query<ModelQuery>,
) -> Result<Response, ApiError> {
    let scope = owner(&state, &headers, &auth, query.scope.unwrap_or_default()).await?;
    let id = query
        .model
        .filter(|model| model.starts_with(CUSTOM_MODEL_PREFIX))
        .ok_or(ApiError::Invalid(
            "`model` must be the id of a model you added, `custom/...`.",
        ))?;
    if !state.store.delete_custom_model(scope, &id).await? {
        return Err(ApiError::NotFound);
    }
    reload(&state).await?;
    Ok(ok(json!({ "id": id, "deleted": true })))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::store::AdminStore as _;
    use crate::testing::Harness;

    #[tokio::test]
    async fn a_team_adds_its_own_key_and_the_model_becomes_available_to_it() {
        let h = Harness::new().await;
        let added = h
            .post_as_session(
                &h.session,
                "/api/v1/providers",
                json!({ "kind": "fal", "key": "fal-team-key-1234" }),
            )
            .await;
        assert_eq!(added.status, 201, "{}", added.body());
        let connection = added.data();
        assert_eq!(connection["scope"], "team");
        assert_eq!(connection["keyHint"], "1234");
        assert!(connection.get("key").is_none(), "the key is never returned");
        assert!(connection["checkedAt"].is_string(), "added means tested");

        let listed = h.get_as_session(&h.session, "/api/v1/providers").await;
        assert_eq!(listed.status, 200);
        assert_eq!(
            listed.data()["connections"].as_array().map(Vec::len),
            Some(1)
        );

        let routes = h
            .get_as_session(
                &h.session,
                "/api/v1/providers/routes?model=bytedance%2Fseedance-2.0",
            )
            .await;
        assert_eq!(routes.status, 200, "{}", routes.body());
        assert_eq!(routes.data()["available"], true);
        assert_eq!(routes.data()["routes"][0]["scope"], "team");

        let id = connection["id"].as_str().expect("an id").to_owned();
        let off = h
            .patch_as_session(
                &h.session,
                &format!("/api/v1/providers/{id}"),
                json!({ "enabled": false }),
            )
            .await;
        assert_eq!(off.status, 200, "{}", off.body());
        let gone = h
            .delete_as_session(&h.session, &format!("/api/v1/providers/{id}"))
            .await;
        assert_eq!(gone.status, 200);
    }

    #[tokio::test]
    async fn only_a_platform_admin_touches_the_instance_and_a_team_names_no_address() {
        let h = Harness::new().await;
        let refused = h
            .post_as_session(
                &h.session,
                "/api/v1/providers",
                json!({ "scope": "instance", "kind": "openrouter", "key": "sk-or-1" }),
            )
            .await;
        assert_eq!(refused.status, 403, "{}", refused.body());
        let local = h
            .post_as_session(
                &h.session,
                "/api/v1/providers",
                json!({ "kind": "comfyui", "baseUrl": "http://10.0.0.5:8188" }),
            )
            .await;
        assert_eq!(
            local.status, 400,
            "a team cannot point the instance at its network"
        );

        assert!(
            h.store
                .set_platform_admin(h.user, true)
                .await
                .expect("grant")
        );
        let comfy = h
            .post_as_session(
                &h.session,
                "/api/v1/providers",
                json!({ "scope": "instance", "kind": "comfyui", "baseUrl": "http://10.0.0.5:8188" }),
            )
            .await;
        assert_eq!(comfy.status, 201, "{}", comfy.body());
        let id = comfy.data()["id"].as_str().expect("an id").to_owned();
        let model = h
            .post_as_session(
                &h.session,
                &format!("/api/v1/providers/{id}/models"),
                json!({
                    "scope": "instance", "slug": "flux-local", "kind": "image", "upstream": "flux",
                    "template": {
                        "workflow": { "6": { "inputs": { "text": "" } }, "9": { "inputs": {} } },
                        "bind": { "prompt": ["6", "inputs", "text"] },
                        "outputs": ["9"]
                    }
                }),
            )
            .await;
        assert_eq!(model.status, 201, "{}", model.body());
        let models = h.get("/api/v1/models?available=true").await;
        assert!(
            models.data()["models"]
                .as_array()
                .is_some_and(|list| list.iter().any(|model| model["id"] == "custom/flux-local")),
            "an added model shows once its connection serves it"
        );
        let default = h
            .post_as_session(
                &h.session,
                "/api/v1/providers/defaults",
                json!({ "role": "image", "model": "custom/flux-local" }),
            )
            .await;
        assert_eq!(default.status, 200, "{}", default.body());
        assert_eq!(default.data()["model"], "custom/flux-local");
    }
}
