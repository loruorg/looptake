//! The one place a model id becomes the calls that run it.
//!
//! A [`Router`] holds the current [`ProviderConfig`], built into live adapters. Reloading swaps
//! the whole set at once, so a call in flight keeps the set it started with. Rules:
//!
//! - Order: a team's own connections first, then the instance's. Within each, an admin's route
//!   priority for the model, else the connection's position.
//! - A model runs on a connection only when the route is on, the adapter knows an upstream id for
//!   it, and the provider's live list (when known) still has that id.
//! - Fallback moves to the next route only on a failure another provider can fix (see
//!   [`fails_over`]). A refusal of the input, a timeout after the request was sent, or a
//!   malformed answer stops: the same input fails again, or the first provider may have charged.
//! - A job, once accepted, is polled on the connection that accepted it (see [`JobHandle`]).

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use looptake_core::catalog::{Catalog, CatalogModel};
use looptake_core::{
    Capability, ConnectionId, ConnectionRecord, ConnectionScope, ModelRole, ProviderConfig,
    ProviderKind, RouteRecord, TeamId,
};
use serde_json::Value;

use super::adapter::{Adapter, LiveModels, Target};
use super::build::AdapterFactory;
use super::handle::JobHandle;
use crate::error::{ProviderError, ProviderResult};
use crate::traces::Traces;

/// One live connection.
#[derive(Debug, Clone)]
pub struct Connection {
    pub id: ConnectionId,
    pub scope: ConnectionScope,
    pub kind: ProviderKind,
    pub label: String,
    pub position: i32,
    /// Off: no new job runs here, but a job it accepted is still polled to its end.
    pub enabled: bool,
    pub adapter: Arc<dyn Adapter>,
}

impl Connection {
    /// Whether a job here is paid by the team at the provider.
    #[must_use]
    pub const fn team_owned(&self) -> bool {
        matches!(self.scope, ConnectionScope::Team(_))
    }
}

/// One way to run one model.
#[derive(Debug, Clone)]
pub struct Route {
    pub connection: Connection,
    pub model: Arc<CatalogModel>,
    pub upstream: String,
    pub template: Option<Arc<Value>>,
}

impl Route {
    /// What the adapter is handed.
    #[must_use]
    pub fn target(&self) -> Target<'_> {
        Target {
            model: &self.model,
            upstream: &self.upstream,
            template: self.template.as_deref(),
        }
    }
}

/// One connection's place for one model, as the settings screen shows it.
#[derive(Debug, Clone)]
pub struct RouteChoice {
    pub connection: Connection,
    /// The provider's id for the model. `None`: the provider has none bundled and the admin gave
    /// none, so the route cannot run until one is given.
    pub upstream: Option<String>,
    pub enabled: bool,
    /// False when the provider's own list no longer has the model.
    pub listed: bool,
    pub priority: i32,
}

/// A chat model on one connection.
#[derive(Debug, Clone)]
pub struct ChatRoute {
    pub connection: Connection,
    pub upstream: String,
}

/// A model an admin added, as the router holds it.
#[derive(Debug, Clone)]
struct Custom {
    model: Arc<CatalogModel>,
    connection: ConnectionId,
    upstream: String,
    template: Option<Arc<Value>>,
}

/// One built configuration.
#[derive(Debug, Default)]
struct Routes {
    /// Built, by position. Off ones still answer for the jobs they accepted.
    connections: Vec<Connection>,
    records: HashMap<(String, ConnectionId), RouteRecord>,
    custom: BTreeMap<String, Custom>,
    defaults: BTreeMap<ModelRole, String>,
    /// Connections that are on but could not be built, and why.
    problems: BTreeMap<ConnectionId, String>,
}

/// Whether another route may succeed where this one failed, without the risk of paying twice.
///
/// Yes: our key was refused, our balance is out (`402`), the provider is down or throttling us,
/// it does not serve the model or the input shape, or the connection is misconfigured. A
/// transport failure is one the transport itself retries, so it is no new risk.
///
/// No: the provider refused the input (it fails everywhere), a timeout (the provider may have
/// started the job), or an answer we could not read (it may have been charged).
#[must_use]
pub fn fails_over(error: &ProviderError) -> bool {
    match error {
        ProviderError::Unauthorized { .. }
        | ProviderError::RateLimited { .. }
        | ProviderError::Unavailable { .. }
        | ProviderError::Unsupported { .. }
        | ProviderError::NotFound { .. }
        | ProviderError::Transport { .. }
        | ProviderError::Config(_)
        | ProviderError::Rejected { status: 402, .. } => true,
        ProviderError::Exhausted { last, .. } => fails_over(last),
        ProviderError::Timeout { .. }
        | ProviderError::Rejected { .. }
        | ProviderError::Malformed { .. }
        | ProviderError::ContentRefused { .. }
        | ProviderError::Blocked { .. }
        | ProviderError::TooLarge { .. }
        | ProviderError::UnsupportedMedia { .. } => false,
    }
}

/// The refusal for a model nothing serves. Terminal, so a job refunds.
pub const NO_ROUTE: ProviderError = ProviderError::Config(
    "no provider serves this model. Add one in Settings, Providers, or turn its route on",
);

/// Builds, holds and swaps the route set.
#[derive(Debug)]
pub struct Router {
    routes: RwLock<Arc<Routes>>,
    /// What each provider serves now, by connection. Kept across reloads.
    live: Mutex<BTreeMap<ConnectionId, LiveModels>>,
    factory: Arc<dyn AdapterFactory>,
    pub(super) traces: Traces,
}

impl Router {
    /// A router with nothing configured: every model is unavailable until [`Self::load`].
    #[must_use]
    pub fn new(factory: Arc<dyn AdapterFactory>) -> Self {
        Self {
            routes: RwLock::new(Arc::new(Routes::default())),
            live: Mutex::new(BTreeMap::new()),
            factory,
            traces: Traces::default(),
        }
    }

    /// The same router, with its language-model calls traced.
    #[must_use]
    pub fn with_traces(mut self, traces: Traces) -> Self {
        self.traces = traces;
        self
    }

    /// Build `config` and make it current. A connection that cannot be built is skipped and
    /// reported by [`Self::problems`]; the rest still serve.
    pub fn load(&self, config: &ProviderConfig) {
        let mut problems = BTreeMap::new();
        let mut connections: Vec<Connection> = config
            .connections
            .iter()
            .filter_map(|record| match self.factory.adapter(record) {
                Ok(adapter) => Some(connection(record, adapter)),
                Err(reason) => {
                    if record.enabled {
                        tracing::warn!(connection = %record.id, kind = %record.kind, %reason, "a provider connection could not be built");
                        problems.insert(record.id, reason);
                    }
                    None
                }
            })
            .collect();
        connections.sort_by_key(|connection| (connection.position, connection.id));
        let records = config
            .routes
            .iter()
            .map(|route| ((route.model_id.clone(), route.connection_id), route.clone()))
            .collect();
        let custom = config
            .custom_models
            .iter()
            .map(|custom| {
                (
                    custom.model.id.clone(),
                    Custom {
                        model: Arc::new(custom.model.clone()),
                        connection: custom.connection_id,
                        upstream: custom.upstream.clone(),
                        template: custom.template.clone().map(Arc::new),
                    },
                )
            })
            .collect();
        Catalog::set_custom(
            &config
                .custom_models
                .iter()
                .map(|custom| custom.model.clone())
                .collect::<Vec<_>>(),
        );
        let routes = Routes {
            connections,
            records,
            custom,
            defaults: config.defaults.iter().cloned().collect(),
            problems,
        };
        *self.routes.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(routes);
    }

    fn current(&self) -> Arc<Routes> {
        Arc::clone(&self.routes.read().unwrap_or_else(PoisonError::into_inner))
    }

    /// Connections that are on but could not be built, with the reason.
    #[must_use]
    pub fn problems(&self) -> BTreeMap<ConnectionId, String> {
        self.current().problems.clone()
    }

    /// Every built connection, on or off, by position.
    #[must_use]
    pub fn connections(&self) -> Vec<Connection> {
        self.current().connections.clone()
    }

    /// A live connection by id, whatever its scope.
    #[must_use]
    pub fn connection(&self, id: ConnectionId) -> Option<Connection> {
        self.current()
            .connections
            .iter()
            .find(|connection| connection.id == id)
            .cloned()
    }

    /// The connection that ran a job.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Config`] when it was removed or turned off since, or when a job from
    /// before the router finds no `OpenRouter` connection.
    pub fn owner(&self, handle: &JobHandle) -> ProviderResult<Connection> {
        let routes = self.current();
        let found = match handle {
            JobHandle::On { connection, .. } => routes
                .connections
                .iter()
                .find(|candidate| candidate.id == *connection),
            JobHandle::Legacy(_) => routes.connections.iter().find(|candidate| {
                candidate.kind == ProviderKind::OpenRouter
                    && candidate.scope == ConnectionScope::Instance
                    && candidate.enabled
            }),
        };
        found.cloned().ok_or(ProviderError::Config(
            "the provider connection that ran this job was removed",
        ))
    }

    /// The model with this id: a catalog model, or one an admin added.
    #[must_use]
    pub fn model(&self, id: &str) -> Option<Arc<CatalogModel>> {
        if let Some(model) = Catalog::get().model(id) {
            return Some(Arc::new(model.clone()));
        }
        self.current()
            .custom
            .get(id)
            .map(|custom| Arc::clone(&custom.model))
    }

    /// Every model an admin added, in id order.
    #[must_use]
    pub fn custom_models(&self) -> Vec<Arc<CatalogModel>> {
        self.current()
            .custom
            .values()
            .map(|custom| Arc::clone(&custom.model))
            .collect()
    }

    /// Every way to run `model` for `team`, best first. Empty: the model is not offered.
    #[must_use]
    pub fn routes(&self, model: &str, team: Option<TeamId>) -> Vec<Route> {
        let routes = self.current();
        if let Some(custom) = routes.custom.get(model) {
            return routes
                .connections
                .iter()
                .filter(|connection| {
                    connection.id == custom.connection
                        && connection.enabled
                        && connection.scope.reaches(team)
                })
                .map(|connection| Route {
                    connection: connection.clone(),
                    model: Arc::clone(&custom.model),
                    upstream: custom.upstream.clone(),
                    template: custom.template.clone(),
                })
                .collect();
        }
        let Some(catalog) = Catalog::get().model(model) else {
            return Vec::new();
        };
        let capability = Capability::of(catalog.kind);
        let live = self.live.lock().unwrap_or_else(PoisonError::into_inner);
        let mut found: Vec<((u8, i32), Route)> = Vec::new();
        let mut shared: Option<Arc<CatalogModel>> = None;
        for connection in &routes.connections {
            if !connection.enabled
                || !connection.scope.reaches(team)
                || !connection.kind.serves(capability)
            {
                continue;
            }
            let record = routes.records.get(&(model.to_owned(), connection.id));
            if record.is_some_and(|record| !record.enabled) {
                continue;
            }
            let Some(upstream) = record
                .and_then(|record| record.upstream.clone())
                .or_else(|| connection.adapter.upstream(catalog))
            else {
                continue;
            };
            if live
                .get(&connection.id)
                .is_some_and(|known| !known.serves(capability, &upstream))
            {
                continue;
            }
            let rank = u8::from(!connection.team_owned());
            let priority = record.map_or(connection.position, |record| record.priority);
            let model = Arc::clone(shared.get_or_insert_with(|| Arc::new(catalog.clone())));
            found.push((
                (rank, priority),
                Route {
                    connection: connection.clone(),
                    model,
                    upstream,
                    template: None,
                },
            ));
        }
        found.sort_by_key(|(order, _)| *order);
        found.into_iter().map(|(_, route)| route).collect()
    }

    /// Every connection that could run `model` for `team`, in route order, whether or not its
    /// route is on: what the settings screen reorders.
    #[must_use]
    pub fn route_table(&self, model: &str, team: Option<TeamId>) -> Vec<RouteChoice> {
        let routes = self.current();
        let custom = routes.custom.get(model);
        let catalog = Catalog::get().model(model);
        let capability = match (custom, catalog) {
            (Some(custom), _) => Capability::of(custom.model.kind),
            (None, Some(catalog)) => Capability::of(catalog.kind),
            (None, None) => return Vec::new(),
        };
        let live = self.live.lock().unwrap_or_else(PoisonError::into_inner);
        let mut found: Vec<((u8, i32), RouteChoice)> = routes
            .connections
            .iter()
            .filter(|connection| connection.scope.reaches(team))
            .filter_map(|connection| {
                let record = routes.records.get(&(model.to_owned(), connection.id));
                let upstream = match (custom, catalog) {
                    (Some(custom), _) => (custom.connection == connection.id)
                        .then(|| custom.upstream.clone())?
                        .into(),
                    (None, Some(catalog)) => {
                        if !connection.kind.serves(capability) {
                            return None;
                        }
                        let upstream = record
                            .and_then(|record| record.upstream.clone())
                            .or_else(|| connection.adapter.upstream(catalog));
                        if upstream.is_none() && record.is_none() {
                            return None;
                        }
                        upstream
                    }
                    (None, None) => return None,
                };
                let listed = upstream.as_deref().is_some_and(|upstream| {
                    live.get(&connection.id)
                        .is_none_or(|known| known.serves(capability, upstream))
                });
                let priority = record.map_or(connection.position, |record| record.priority);
                Some((
                    (u8::from(!connection.team_owned()), priority),
                    RouteChoice {
                        connection: connection.clone(),
                        upstream,
                        enabled: connection.enabled && record.is_none_or(|record| record.enabled),
                        listed,
                        priority,
                    },
                ))
            })
            .collect();
        found.sort_by_key(|(order, _)| *order);
        found.into_iter().map(|(_, choice)| choice).collect()
    }

    /// Whether anything serves `model` for `team`.
    #[must_use]
    pub fn available(&self, model: &str, team: Option<TeamId>) -> bool {
        !self.routes(model, team).is_empty()
    }

    /// Every connection that serves the chat model `model` for `team`, best first.
    #[must_use]
    pub fn chat_routes(&self, model: &str, team: Option<TeamId>) -> Vec<ChatRoute> {
        let routes = self.current();
        let mut found: Vec<((u8, i32), ChatRoute)> = routes
            .connections
            .iter()
            .filter(|connection| {
                connection.enabled
                    && connection.scope.reaches(team)
                    && connection.adapter.chat().is_some()
            })
            .filter_map(|connection| {
                let record = routes.records.get(&(model.to_owned(), connection.id));
                if record.is_some_and(|record| !record.enabled) {
                    return None;
                }
                let upstream = record
                    .and_then(|record| record.upstream.clone())
                    .or_else(|| connection.adapter.chat_upstream(model))?;
                let rank = u8::from(!connection.team_owned());
                let priority = record.map_or(connection.position, |record| record.priority);
                Some((
                    (rank, priority),
                    ChatRoute {
                        connection: connection.clone(),
                        upstream,
                    },
                ))
            })
            .collect();
        found.sort_by_key(|(order, _)| *order);
        found.into_iter().map(|(_, route)| route).collect()
    }

    /// The model `role` runs on for `team`: the admin's choice when something serves it, else
    /// the first preferred model that is served, else the first served model of the role's kind.
    /// `None`: nothing can run this role.
    #[must_use]
    pub fn model_for(&self, role: ModelRole, team: Option<TeamId>) -> Option<String> {
        let routes = self.current();
        let served = |model: &str| {
            if role.is_chat() {
                !self.chat_routes(model, team).is_empty()
            } else {
                self.available(model, team)
            }
        };
        if let Some(chosen) = routes.defaults.get(&role).filter(|model| served(model)) {
            return Some(chosen.clone());
        }
        if let Some(preferred) = role.preferred().iter().find(|model| served(model)) {
            return Some((*preferred).to_owned());
        }
        match role.kinds() {
            Some(kinds) => Catalog::get()
                .models
                .iter()
                .filter(|model| kinds.contains(&model.kind))
                .map(|model| model.id.clone())
                .chain(
                    routes
                        .custom
                        .values()
                        .filter(|custom| kinds.contains(&custom.model.kind))
                        .map(|custom| custom.model.id.clone()),
                )
                .find(|model| served(model)),
            None => routes
                .connections
                .iter()
                .filter(|connection| connection.enabled && connection.scope.reaches(team))
                .flat_map(|connection| connection.adapter.chat_models())
                .find(|model| served(model)),
        }
    }

    /// Ask every connection what it serves now. Run in the background, hourly; a failure keeps
    /// the last answer.
    pub async fn refresh_live(&self) {
        let connections = self.current().connections.clone();
        for connection in connections
            .into_iter()
            .filter(|connection| connection.enabled)
        {
            match connection.adapter.live_models().await {
                Ok(models) => {
                    self.live
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .insert(connection.id, models);
                }
                Err(error) => {
                    tracing::warn!(connection = %connection.id, kind = %connection.kind, %error, "a provider's model list could not be read");
                }
            }
        }
    }

    /// Refresh what each provider serves now and every hour, in the background.
    pub fn keep_fresh(self: &Arc<Self>) {
        let router = Arc::clone(self);
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(3_600));
            loop {
                tick.tick().await;
                router.refresh_live().await;
            }
        });
    }

    /// Record what a connection serves, for tests and for a caller that read it itself.
    pub fn set_live(&self, connection: ConnectionId, models: LiveModels) {
        self.live
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(connection, models);
    }

    /// The settings screen's "Test" for a connection that is not saved yet, or one that is.
    ///
    /// # Errors
    ///
    /// Why the connection cannot be built, or what the provider answered.
    pub async fn check(&self, record: &ConnectionRecord) -> ProviderResult<()> {
        let adapter = self.factory.adapter(record).map_err(|reason| {
            tracing::info!(%reason, "a provider connection could not be built for a check");
            ProviderError::Config("the connection's settings or key are not usable")
        })?;
        adapter.check().await
    }
}

fn connection(record: &ConnectionRecord, adapter: Arc<dyn Adapter>) -> Connection {
    Connection {
        id: record.id,
        scope: record.scope,
        kind: record.kind,
        label: record.label.clone(),
        position: record.position,
        enabled: record.enabled,
        adapter,
    }
}

/// Run `call` on each route in order, moving on only when [`fails_over`] says so.
///
/// # Errors
///
/// [`NO_ROUTE`] for no route, else the last route's failure.
pub async fn first_ok<'a, T, R, F, Fut>(routes: &'a [R], call: F) -> ProviderResult<(T, &'a R)>
where
    F: Fn(&'a R) -> Fut,
    Fut: std::future::Future<Output = ProviderResult<T>>,
    R: RouteLabel,
{
    let mut last = NO_ROUTE;
    for (index, route) in routes.iter().enumerate() {
        match call(route).await {
            Ok(value) => return Ok((value, route)),
            Err(error) if fails_over(&error) && index + 1 < routes.len() => {
                tracing::warn!(connection = %route.connection_id(), %error, "falling over to the next provider");
                last = error;
            }
            Err(error) => return Err(error),
        }
    }
    Err(last)
}

/// What [`first_ok`] logs a route by.
pub trait RouteLabel {
    fn connection_id(&self) -> ConnectionId;
}

impl RouteLabel for Route {
    fn connection_id(&self) -> ConnectionId {
        self.connection.id
    }
}

impl RouteLabel for ChatRoute {
    fn connection_id(&self) -> ConnectionId {
        self.connection.id
    }
}
