//! Elements: a workspace's characters, locations, props, products, outfits, voices and styles,
//! called in any prompt with `@handle`.
//!
//! CRUD and versions, the model sheet, the voice preview, the cast builder, the starter cast, the
//! model-backed makers (from a sentence, from photos, from a script) and the likeness check, and
//! [`apply_mentions`], which every run path calls to turn `@mina` into text and references.

use std::collections::BTreeMap;

use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use looptake_core::element::builder::{Brief, MENUS, RawBrief, style_words};
use looptake_core::element::mention::{self, Cast, Composition, Target};
use looptake_core::element::{
    ElementBody, ElementError, ElementImage, ElementKind, ElementVoice, Handle, View, starter,
};
use looptake_core::{ElementId, LabKind, SubjectKind, WorkspaceId};
use looptake_db::elements::{Element, ElementQuery, ElementVersion, Likeness, NewElement, Origin};
use looptake_db::influencers::consent::ConsentTarget;
use serde_json::{Value, json};

use super::consent;
use crate::envelope::{accepted, created, ok};
use crate::error::ApiError;
use crate::extract::{Auth, Body, Id, Paid, Query, Scoped};
use crate::routes::{common, view};
use crate::state::AppState;
use crate::store::{ElementCreation, ElementEdit, NewVersion};

/// The image model a sheet renders on when none is named: it holds a design across many views
/// and spells a name.
pub const SHEET_MODEL: &str = "google/gemini-3-pro-image";
/// The tier a sheet renders at when none is named.
pub const SHEET_TIER: &str = "2K";
/// The longest script `POST /elements/from-script` reads.
pub const MAX_SCRIPT_CHARS: usize = 20_000;
/// The longest idea `POST /elements/from-prompt` reads.
pub const MAX_IDEA_CHARS: usize = 2_000;
/// The longest line a voice preview speaks.
pub const MAX_PREVIEW_CHARS: usize = 300;
/// A likeness check at or above this score keeps the identity.
pub const CONSISTENT_SCORE: u8 = 70;

// ── views ───────────────────────────────────────────────────────────────────

fn body_fields(body: &ElementBody) -> serde_json::Map<String, Value> {
    let mut map = serde_json::Map::new();
    map.insert("name".to_owned(), json!(body.name));
    map.insert("description".to_owned(), json!(body.description));
    map.insert("persona".to_owned(), json!(body.persona));
    map.insert("tags".to_owned(), json!(body.tags));
    map.insert("images".to_owned(), json!(body.images));
    map.insert("voice".to_owned(), json!(body.voice));
    map.insert("palette".to_owned(), json!(body.palette));
    map.insert(
        "cover".to_owned(),
        json!(body.cover().map(|image| image.url.as_str())),
    );
    map
}

/// One element at the version it was read at.
#[must_use]
pub fn element_view(row: &Element) -> Value {
    let mut map = body_fields(&row.version.body);
    let consent = row.likeness.consent();
    for (key, value) in [
        ("id", json!(row.id)),
        ("workspaceId", json!(row.workspace_id)),
        ("kind", json!(row.kind)),
        ("handle", json!(row.handle.as_str())),
        ("mention", json!(format!("@{}", row.handle))),
        ("version", json!(row.version.version)),
        ("currentVersion", json!(row.current_version)),
        ("origin", json!(row.origin.as_str())),
        (
            "subject",
            json!(row.likeness.subject().map(SubjectKind::as_str)),
        ),
        (
            "consentStatus",
            json!(consent.map(looptake_core::ConsentStatus::as_str)),
        ),
        (
            "consentPermitsRender",
            json!(looptake_core::consent::permits_new_render(consent)),
        ),
        ("note", json!(row.version.note)),
        ("createdAt", json!(view::stamp(row.created_at))),
        ("updatedAt", json!(view::stamp(row.updated_at))),
    ] {
        map.insert(key.to_owned(), value);
    }
    Value::Object(map)
}

/// One version, as the history lists it.
#[must_use]
pub fn version_view(row: &ElementVersion) -> Value {
    let mut map = body_fields(&row.body);
    map.insert("version".to_owned(), json!(row.version));
    map.insert("note".to_owned(), json!(row.note));
    map.insert("createdAt".to_owned(), json!(view::stamp(row.created_at)));
    Value::Object(map)
}

fn starter_view(starter: &starter::Starter) -> Value {
    let mut map = body_fields(&starter.body);
    map.insert("handle".to_owned(), json!(starter.handle.as_str()));
    map.insert("kind".to_owned(), json!(starter.kind));
    map.insert("style".to_owned(), json!(starter.style));
    Value::Object(map)
}

// ── wire shapes ─────────────────────────────────────────────────────────────

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImageWire {
    pub url: Option<String>,
    pub view: Option<String>,
    pub label: Option<String>,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VoiceWire {
    pub model: Option<String>,
    pub voice: Option<String>,
    pub sample_url: Option<String>,
}

fn invalid(error: ElementError) -> ApiError {
    ApiError::Invalid(error.message())
}

fn image_of(wire: &ImageWire) -> Result<ElementImage, ApiError> {
    let url = common::web_url(
        wire.url
            .as_deref()
            .ok_or(ApiError::Invalid("`images[].url` is required."))?,
        "images[].url",
    )?;
    let view = View::parse(wire.view.as_deref().unwrap_or("photo")).map_err(invalid)?;
    Ok(ElementImage {
        url,
        view,
        label: wire.label.clone(),
    })
}

fn voice_of(wire: &VoiceWire) -> Result<ElementVoice, ApiError> {
    let clean = |value: &Option<String>| {
        value
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };
    match (
        clean(&wire.model),
        clean(&wire.voice),
        clean(&wire.sample_url),
    ) {
        (Some(model), Some(voice), None) => Ok(ElementVoice::Stock { model, voice }),
        (model, None, Some(sample)) => Ok(ElementVoice::Clone {
            sample_url: common::web_url(&sample, "voice.sampleUrl")?,
            model,
        }),
        _ => Err(invalid(ElementError::VoiceFields)),
    }
}

fn kind_of(raw: Option<&str>) -> Result<ElementKind, ApiError> {
    ElementKind::parse(raw.ok_or(ApiError::Invalid("`kind` is required."))?).map_err(invalid)
}

fn handle_of(raw: Option<&str>) -> Result<Option<Handle>, ApiError> {
    raw.map(|raw| Handle::parse(raw).map_err(invalid))
        .transpose()
}

fn note_of(raw: Option<&str>) -> Result<String, ApiError> {
    let note = raw.unwrap_or_default().trim().to_owned();
    if note.chars().count() > looptake_core::element::MAX_NOTE {
        return Err(invalid(ElementError::Note));
    }
    Ok(note)
}

/// A database conflict, named.
fn conflict(error: looptake_db::DbError) -> ApiError {
    match &error {
        looptake_db::DbError::Conflict { constraint } if constraint.contains("handle") => {
            ApiError::Conflict("`handle` is taken in this workspace: choose another.")
        }
        looptake_db::DbError::Conflict { constraint } if constraint.contains("based_on") => {
            ApiError::Conflict(
                "The element has a newer version than `basedOn`: read it again, then edit.",
            )
        }
        _ => error.into(),
    }
}

// ── saving ──────────────────────────────────────────────────────────────────

/// An element's id, likeness, consent record and audit entry, settled before any model is paid.
struct Prepared {
    id: ElementId,
    likeness: Likeness,
    consent: Option<looptake_db::influencers::consent::NewConsentRecord>,
    audit: Option<looptake_db::audit::NewAuditEntry>,
}

/// Settle what an element's subject needs. A character or a voice can be a real person's
/// likeness: unstated, it is one, and needs an attestation (`subject: "synthetic"` for an invented
/// one). Every other kind is nobody's likeness.
async fn prepare(
    state: &AppState,
    auth: &Auth,
    workspace: WorkspaceId,
    kind: ElementKind,
    subject: SubjectKind,
    attestation: Option<&consent::Attestation>,
    headers: &HeaderMap,
) -> Result<Prepared, ApiError> {
    let id = ElementId::generate(state.entropy.as_ref());
    if !kind.can_be_a_likeness() {
        return Ok(Prepared {
            id,
            likeness: Likeness::Synthetic,
            consent: None,
            audit: None,
        });
    }
    let (record, audit) = consent::for_create(
        state,
        auth,
        workspace,
        ConsentTarget::Element(id),
        subject,
        attestation,
        headers,
    )
    .await?;
    let likeness = if record.is_some() {
        Likeness::RealPerson(looptake_core::ConsentStatus::Attested)
    } else {
        Likeness::Synthetic
    };
    Ok(Prepared {
        id,
        likeness,
        consent: record,
        audit: Some(audit),
    })
}

/// The workspace's handles, for picking a free one.
async fn taken_handles(
    state: &AppState,
    auth: &Auth,
    workspace: WorkspaceId,
) -> Result<Vec<String>, ApiError> {
    Ok(state
        .store
        .list_elements(auth.team, workspace, ElementQuery::default())
        .await?
        .into_iter()
        .map(|row| row.handle.as_str().to_owned())
        .collect())
}

/// Check and save a new element. No handle picks a free one from the name.
#[allow(clippy::too_many_arguments)]
async fn save(
    state: &AppState,
    auth: &Auth,
    workspace: WorkspaceId,
    prepared: Prepared,
    kind: ElementKind,
    handle: Option<Handle>,
    body: ElementBody,
    origin: Origin,
    note: String,
) -> Result<Element, ApiError> {
    let body = body.normalised(kind).map_err(invalid)?;
    let handle = match handle {
        Some(handle) => handle,
        None => looptake_agent::elements::free_handle(
            &body.name,
            &taken_handles(state, auth, workspace).await?,
        ),
    };
    state
        .store
        .create_element(
            auth.team,
            ElementCreation {
                element: NewElement {
                    id: prepared.id,
                    workspace_id: workspace,
                    kind,
                    handle,
                    origin,
                    likeness: prepared.likeness,
                    body,
                    note,
                },
                consent: prepared.consent,
                audit: prepared.audit,
            },
        )
        .await
        .map_err(conflict)
}

/// Read an element the caller may reach.
async fn reachable(state: &AppState, auth: &Auth, id: ElementId) -> Result<Element, ApiError> {
    let row = state.store.element(auth.team, id).await?;
    auth.may_reach(row.workspace_id)?;
    Ok(row)
}

// ── CRUD ────────────────────────────────────────────────────────────────────

#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListQuery {
    pub workspace_id: Option<WorkspaceId>,
    pub kind: Option<String>,
    pub q: Option<String>,
}

/// `GET /elements`.
pub async fn list(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AssetsRead>,
    Query(query): Query<ListQuery>,
) -> Result<Response, ApiError> {
    let workspace = common::workspace(&state, &auth, query.workspace_id).await?;
    let kind = query
        .kind
        .as_deref()
        .filter(|kind| !kind.is_empty())
        .map(|kind| ElementKind::parse(kind).map_err(invalid))
        .transpose()?;
    let search = query
        .q
        .map(|q| q.trim().chars().take(80).collect::<String>())
        .filter(|q| !q.is_empty());
    let rows = state
        .store
        .list_elements(auth.team, workspace.id, ElementQuery { kind, search })
        .await?;
    Ok(ok(rows.iter().map(element_view).collect::<Vec<_>>()))
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateElement {
    pub kind: Option<String>,
    pub handle: Option<String>,
    pub name: Option<String>,
    pub description: Option<String>,
    pub persona: Option<String>,
    pub tags: Option<Vec<String>>,
    pub images: Option<Vec<ImageWire>>,
    pub voice: Option<VoiceWire>,
    pub palette: Option<Vec<String>>,
    pub subject: Option<String>,
    pub consent: Option<consent::Attestation>,
    pub note: Option<String>,
    pub workspace_id: Option<WorkspaceId>,
}

/// `POST /elements`.
pub async fn create(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AssetsWrite>,
    headers: HeaderMap,
    Body(body): Body<CreateElement>,
) -> Result<Response, ApiError> {
    let kind = kind_of(body.kind.as_deref())?;
    let handle = handle_of(body.handle.as_deref())?;
    let element = ElementBody {
        name: body.name.unwrap_or_default(),
        description: body.description.unwrap_or_default(),
        persona: body.persona.unwrap_or_default(),
        tags: body.tags.unwrap_or_default(),
        images: body
            .images
            .unwrap_or_default()
            .iter()
            .map(image_of)
            .collect::<Result<_, _>>()?,
        voice: body.voice.as_ref().map(voice_of).transpose()?,
        palette: body.palette.unwrap_or_default(),
    };
    let element = element.normalised(kind).map_err(invalid)?;
    let note = note_of(body.note.as_deref())?;
    let subject = consent::subject(body.subject.as_deref())?;
    let workspace = common::workspace(&state, &auth, body.workspace_id).await?;
    let prepared = prepare(
        &state,
        &auth,
        workspace.id,
        kind,
        subject,
        body.consent.as_ref(),
        &headers,
    )
    .await?;
    let row = save(
        &state,
        &auth,
        workspace.id,
        prepared,
        kind,
        handle,
        element,
        Origin::Manual,
        note,
    )
    .await?;
    Ok(created(element_view(&row)))
}

/// `GET /elements/{id}`: the element, and for a real person's likeness its consent history.
pub async fn fetch(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AssetsRead>,
    Id(id): Id<ElementId>,
) -> Result<Response, ApiError> {
    let row = reachable(&state, &auth, id).await?;
    let mut value = element_view(&row);
    if matches!(row.likeness, Likeness::RealPerson(_)) {
        let history = state
            .store
            .consent_history(auth.team, ConsentTarget::Element(id))
            .await?;
        value["consentRecords"] =
            json!(history.iter().map(view::consent_record).collect::<Vec<_>>());
    }
    Ok(ok(value))
}

/// What an edit does to the voice: absent keeps it, `null` removes it, a value sets it.
#[derive(Debug, Clone, Default)]
pub enum VoiceEdit {
    #[default]
    Keep,
    Clear,
    Set(VoiceWire),
}

impl<'de> serde::Deserialize<'de> for VoiceEdit {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Option::<VoiceWire>::deserialize(deserializer)
            .map(|voice| voice.map_or(Self::Clear, Self::Set))
    }
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EditElement {
    pub handle: Option<String>,
    pub name: Option<String>,
    pub description: Option<String>,
    pub persona: Option<String>,
    pub tags: Option<Vec<String>>,
    pub images: Option<Vec<ImageWire>>,
    /// `null` clears the voice.
    #[serde(default)]
    pub voice: VoiceEdit,
    pub palette: Option<Vec<String>>,
    /// Make this old version's content the newest version.
    pub restore_version: Option<i32>,
    pub note: Option<String>,
    pub based_on: Option<i32>,
}

impl EditElement {
    fn changes_content(&self) -> bool {
        self.name.is_some()
            || self.description.is_some()
            || self.persona.is_some()
            || self.tags.is_some()
            || self.images.is_some()
            || !matches!(self.voice, VoiceEdit::Keep)
            || self.palette.is_some()
    }
}

/// `PATCH /elements/{id}`: a content change writes the next version; a handle change renames.
pub async fn edit(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AssetsWrite>,
    Id(id): Id<ElementId>,
    Body(body): Body<EditElement>,
) -> Result<Response, ApiError> {
    let row = reachable(&state, &auth, id).await?;
    let handle = handle_of(body.handle.as_deref())?.filter(|handle| *handle != row.handle);
    let note = note_of(body.note.as_deref())?;
    let content = match (body.restore_version, body.changes_content()) {
        (Some(_), true) => {
            return Err(ApiError::Invalid(
                "`restoreVersion` restores a whole version: send it without content fields.",
            ));
        }
        (Some(version), false) => Some(
            state
                .store
                .element_version(auth.team, id, version)
                .await?
                .body,
        ),
        (None, true) => Some(merged(&row.version.body, &body)?),
        (None, false) => None,
    };
    let next = content
        .map(|content| content.normalised(row.kind).map_err(invalid))
        .transpose()?
        .map(|content| NewVersion {
            body: content,
            note: match (body.restore_version, note.is_empty()) {
                (Some(version), true) => format!("Restored version {version}."),
                _ => note.clone(),
            },
            based_on: body.based_on,
        });
    let edit = match (next, handle) {
        (Some(next), Some(handle)) => ElementEdit::Both(next, handle),
        (Some(next), None) => ElementEdit::Version(next),
        (None, Some(handle)) => ElementEdit::Handle(handle),
        (None, None) => return Ok(ok(element_view(&row))),
    };
    let row = state
        .store
        .edit_element(auth.team, id, edit)
        .await
        .map_err(conflict)?;
    Ok(ok(element_view(&row)))
}

/// The current content with an edit's fields laid over it.
fn merged(current: &ElementBody, edit: &EditElement) -> Result<ElementBody, ApiError> {
    Ok(ElementBody {
        name: edit.name.clone().unwrap_or_else(|| current.name.clone()),
        description: edit
            .description
            .clone()
            .unwrap_or_else(|| current.description.clone()),
        persona: edit
            .persona
            .clone()
            .unwrap_or_else(|| current.persona.clone()),
        tags: edit.tags.clone().unwrap_or_else(|| current.tags.clone()),
        images: match &edit.images {
            Some(images) => images.iter().map(image_of).collect::<Result<_, _>>()?,
            None => current.images.clone(),
        },
        voice: match &edit.voice {
            VoiceEdit::Set(voice) => Some(voice_of(voice)?),
            VoiceEdit::Clear => None,
            VoiceEdit::Keep => current.voice.clone(),
        },
        palette: edit
            .palette
            .clone()
            .unwrap_or_else(|| current.palette.clone()),
    })
}

/// `DELETE /elements/{id}`: the element and every version. Takes already made keep their outputs.
pub async fn delete_one(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AssetsWrite>,
    Id(id): Id<ElementId>,
) -> Result<Response, ApiError> {
    reachable(&state, &auth, id).await?;
    if !state.store.delete_element(auth.team, id).await? {
        return Err(ApiError::NotFound);
    }
    Ok(ok(json!({ "id": id, "deleted": true })))
}

/// `GET /elements/{id}/versions`: newest first.
pub async fn versions(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AssetsRead>,
    Id(id): Id<ElementId>,
) -> Result<Response, ApiError> {
    reachable(&state, &auth, id).await?;
    let rows = state.store.element_versions(auth.team, id).await?;
    Ok(ok(rows.iter().map(version_view).collect::<Vec<_>>()))
}

/// `GET /elements/{id}/versions/{version}`.
pub async fn version(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AssetsRead>,
    axum::extract::Path((id, version)): axum::extract::Path<(String, String)>,
) -> Result<Response, ApiError> {
    let id: ElementId = id
        .parse()
        .map_err(|_| ApiError::Invalid("The id in the path is not a valid id."))?;
    let version: i32 =
        version
            .parse()
            .ok()
            .filter(|version| *version >= 1)
            .ok_or(ApiError::Invalid(
                "The version in the path must be 1 or more.",
            ))?;
    reachable(&state, &auth, id).await?;
    let row = state.store.element_version(auth.team, id, version).await?;
    Ok(ok(version_view(&row)))
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AddImage {
    pub url: Option<String>,
    /// A succeeded Lab item: its first picture is added.
    pub item_id: Option<uuid::Uuid>,
    pub view: Option<String>,
    pub label: Option<String>,
    /// Replace the images of the same view rather than add to them.
    pub replace: Option<bool>,
}

/// `POST /elements/{id}/images`: add a picture (a URL or a Lab take, such as a sheet just made)
/// as the next version.
pub async fn add_image(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AssetsWrite>,
    Id(id): Id<ElementId>,
    Body(body): Body<AddImage>,
) -> Result<Response, ApiError> {
    let row = reachable(&state, &auth, id).await?;
    let view = View::parse(body.view.as_deref().unwrap_or("sheet")).map_err(invalid)?;
    let url = match (body.url.as_deref(), body.item_id) {
        (Some(url), None) => common::web_url(url, "url")?,
        (None, Some(item)) => take_picture(&state, &auth, row.workspace_id, item).await?,
        _ => {
            return Err(ApiError::Invalid(
                "Send `url` or `itemId`: the picture to add.",
            ));
        }
    };
    let mut content = row.version.body.clone();
    if body.replace.unwrap_or(false) {
        content.images.retain(|image| image.view != view);
    }
    content.images.retain(|image| image.url != url);
    content.images.insert(
        0,
        ElementImage {
            url,
            view,
            label: body.label,
        },
    );
    let content = content.normalised(row.kind).map_err(invalid)?;
    let row = state
        .store
        .edit_element(
            auth.team,
            id,
            ElementEdit::Version(NewVersion {
                body: content,
                note: format!("Added a {} image.", view.as_str().replace('_', "-")),
                based_on: None,
            }),
        )
        .await
        .map_err(conflict)?;
    Ok(ok(element_view(&row)))
}

/// The first picture a succeeded Lab item made, in the element's workspace.
async fn take_picture(
    state: &AppState,
    auth: &Auth,
    workspace: WorkspaceId,
    item: uuid::Uuid,
) -> Result<String, ApiError> {
    let (run, item) = state.store.lab_item(auth.team, item).await?;
    if run.workspace_id != workspace {
        return Err(ApiError::NotFound);
    }
    if item.status != looptake_db::lab::ItemStatus::Succeeded {
        return Err(ApiError::Conflict(
            "That take has not succeeded: wait for it, then add it.",
        ));
    }
    item.outputs
        .as_array()
        .into_iter()
        .flatten()
        .find(|output| output["kind"].as_str() == Some("image"))
        .and_then(|output| output["url"].as_str())
        .map(str::to_owned)
        .ok_or(ApiError::Invalid("That take made no picture."))
}

/// `POST /elements/{id}/consent`: attest, withdraw or refuse consent for a real person's
/// likeness. A withdrawal stops every new render that mentions it.
pub async fn consent(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AssetsWrite>,
    Id(id): Id<ElementId>,
    headers: HeaderMap,
    Body(body): Body<consent::RecordConsent>,
) -> Result<Response, ApiError> {
    let row = reachable(&state, &auth, id).await?;
    if !matches!(row.likeness, Likeness::RealPerson(_)) {
        return Err(ApiError::Conflict(
            "This element is not a real person's likeness: it has no consent to record.",
        ));
    }
    let (record, audit, action) = consent::decision(
        &state,
        &auth,
        row.workspace_id,
        ConsentTarget::Element(id),
        &body,
        &headers,
    )
    .await?;
    let written = state.store.record_consent(auth.team, record, audit).await?;
    Ok(ok(json!({
        "elementId": id,
        "consentStatus": action.resulting_status().as_str(),
        "consentPermitsRender": action.resulting_status().permits_new_render(),
        "record": view::consent_record(&written),
    })))
}

// ── built-ins ───────────────────────────────────────────────────────────────

/// `GET /elements/builder`: the cast builder's menus.
pub async fn builder(_auth: Scoped<crate::extract::AssetsRead>) -> Result<Response, ApiError> {
    Ok(ok(json!({ "menus": MENUS })))
}

/// `GET /elements/starters`: Looptake's own original characters, to copy into a workspace.
pub async fn starters(_auth: Scoped<crate::extract::AssetsRead>) -> Result<Response, ApiError> {
    Ok(ok(starter::starters()
        .iter()
        .map(starter_view)
        .collect::<Vec<_>>()))
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CopyStarter {
    /// The handle in the workspace. Default: the starter's, numbered if taken.
    pub handle: Option<String>,
    pub workspace_id: Option<WorkspaceId>,
}

/// `POST /elements/starters/{handle}`: copy a starter into the workspace as a new element.
pub async fn copy_starter(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AssetsWrite>,
    Id(handle): Id<String>,
    headers: HeaderMap,
    Body(body): Body<CopyStarter>,
) -> Result<Response, ApiError> {
    let starter = starter::starter(&handle).ok_or(ApiError::NotFound)?;
    let workspace = common::workspace(&state, &auth, body.workspace_id).await?;
    let handle = match handle_of(body.handle.as_deref())? {
        Some(handle) => handle,
        None => looptake_agent::elements::free_handle(
            starter.handle.as_str(),
            &taken_handles(&state, &auth, workspace.id).await?,
        ),
    };
    let prepared = prepare(
        &state,
        &auth,
        workspace.id,
        starter.kind,
        SubjectKind::Synthetic,
        None,
        &headers,
    )
    .await?;
    let row = save(
        &state,
        &auth,
        workspace.id,
        prepared,
        starter.kind,
        Some(handle),
        starter.body.clone(),
        Origin::Starter,
        "Copied from the starter cast.".to_owned(),
    )
    .await?;
    Ok(created(element_view(&row)))
}

// ── mentions ────────────────────────────────────────────────────────────────

/// The cast a text mentions, each at its current version or the version `pins` names.
pub async fn cast_of(
    state: &AppState,
    team: looptake_core::TeamId,
    workspace: WorkspaceId,
    text: &str,
    pins: &BTreeMap<String, i32>,
) -> Result<Vec<Cast>, ApiError> {
    let handles = mention::handles(text);
    if handles.is_empty() {
        return Ok(Vec::new());
    }
    let rows = state
        .store
        .elements_by_handle(team, workspace, handles)
        .await?;
    let mut cast = Vec::with_capacity(rows.len());
    for row in rows {
        let (version, body) = match pins.get(row.handle.as_str()) {
            Some(&pinned) if pinned != row.current_version => {
                let pinned = state.store.element_version(team, row.id, pinned).await?;
                (pinned.version, pinned.body)
            }
            _ => (row.version.version, row.version.body),
        };
        cast.push(Cast {
            id: row.id,
            handle: row.handle,
            kind: row.kind,
            version,
            body,
            consent: row.likeness.consent(),
        });
    }
    Ok(cast)
}

/// Compose a text against the workspace's elements.
///
/// # Errors
///
/// 409 when a mentioned likeness may not be rendered; the store's own failures.
pub async fn compose_text(
    state: &AppState,
    team: looptake_core::TeamId,
    workspace: WorkspaceId,
    text: &str,
    target: Target,
    pins: &BTreeMap<String, i32>,
) -> Result<Composition, ApiError> {
    let cast = cast_of(state, team, workspace, text, pins).await?;
    mention::compose(text, &cast, target).map_err(|_| {
        ApiError::Conflict(
            "A mentioned element is a real person's likeness whose consent was withdrawn or \
             refused: it cannot be used in new work.",
        )
    })
}

/// Resolve a run's `@mentions` in place: each becomes its element's name, a block describing
/// them is added, and the most useful views are attached after the caller's own references, as
/// many as every model of the run takes. Only image and video runs resolve; the text of a speech
/// or a tool run is used as written.
///
/// # Errors
///
/// As [`compose_text`], and 400 when the composed prompt is too long.
pub async fn apply_mentions(
    state: &AppState,
    team: looptake_core::TeamId,
    workspace: WorkspaceId,
    spec: &mut super::lab::RunSpec,
    models: &[&looptake_core::CatalogModel],
) -> Result<Option<Composition>, ApiError> {
    if !matches!(spec.kind, LabKind::Image | LabKind::Video)
        || mention::mentions(&spec.prompt).is_empty()
    {
        return Ok(None);
    }
    let taken = spec
        .references
        .iter()
        .filter(|url| {
            looptake_providers::ReferenceKind::of_url(url)
                == looptake_providers::ReferenceKind::Image
        })
        .count();
    let composition = compose_text(
        state,
        team,
        workspace,
        &spec.prompt,
        Target::for_models(models, taken),
        &BTreeMap::new(),
    )
    .await?;
    if composition.prompt.chars().count() > super::lab::MAX_PROMPT_CHARS {
        return Err(ApiError::Invalid(
            "The prompt with its elements described is longer than 8,000 characters. Shorten \
             the prompt or the elements' descriptions.",
        ));
    }
    spec.prompt.clone_from(&composition.prompt);
    spec.references
        .extend(composition.references.iter().cloned());
    Ok(Some(composition))
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResolveBody {
    pub prompt: Option<String>,
    /// The run's models; their smallest reference limit applies.
    pub models: Option<Vec<String>>,
    /// Without `models`: `image` or `video`, on the default model of that kind.
    pub kind: Option<String>,
    /// References the caller attaches already.
    pub references: Option<Vec<String>>,
    /// Handle to version: use that version rather than the current one.
    pub pins: Option<BTreeMap<String, i32>>,
    pub workspace_id: Option<WorkspaceId>,
}

/// `POST /elements/resolve`: what a prompt's mentions become, without running anything: the
/// composed text, the references chosen, and handles that matched nothing.
pub async fn resolve(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AssetsRead>,
    Body(body): Body<ResolveBody>,
) -> Result<Response, ApiError> {
    use looptake_core::catalog::{Catalog, DEFAULT_IMAGE_MODEL, DEFAULT_VIDEO_MODEL};

    let prompt = common::required_text(
        body.prompt.as_deref(),
        super::lab::MAX_PROMPT_CHARS,
        "`prompt` is required.",
        "`prompt` is longer than 8,000 characters.",
    )?;
    let ids: Vec<String> = match (body.models, body.kind.as_deref()) {
        (Some(models), _) if !models.is_empty() => models,
        (_, None | Some("video")) => vec![DEFAULT_VIDEO_MODEL.to_owned()],
        (_, Some("image")) => vec![DEFAULT_IMAGE_MODEL.to_owned()],
        _ => return Err(ApiError::Invalid("`kind` must be image or video.")),
    };
    if ids.len() > super::lab::MAX_MODELS {
        return Err(ApiError::Invalid("`models` must name one to six models."));
    }
    let models = ids
        .iter()
        .map(|id| {
            Catalog::get().model(id).ok_or(ApiError::Invalid(
                "`models` names a model GET /models does not list.",
            ))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let references = body.references.unwrap_or_default();
    for url in &references {
        common::web_url(url, "references")?;
    }
    let pins = body.pins.unwrap_or_default();
    if pins.values().any(|version| *version < 1) {
        return Err(ApiError::Invalid("`pins` versions are 1 or more."));
    }
    let workspace = common::workspace(&state, &auth, body.workspace_id).await?;
    let target = Target::for_models(&models, references.len());
    let composition = compose_text(&state, auth.team, workspace.id, &prompt, target, &pins).await?;
    Ok(ok(json!({
        "prompt": composition.prompt,
        "references": references.iter().chain(&composition.references).collect::<Vec<_>>(),
        "elements": composition.elements,
        "unknown": composition.unknown,
        "maxReferences": target.max_references,
    })))
}

// ── paid work: sheets and voices ────────────────────────────────────────────

/// Read a run body built here through the same checks as `POST /lab/runs`.
fn run_spec(
    raw: Value,
) -> Result<
    (
        super::lab::RunSpec,
        Vec<&'static looptake_core::CatalogModel>,
    ),
    ApiError,
> {
    let body: super::lab::CreateRun = serde_json::from_value(raw)
        .map_err(|_| ApiError::Invalid("The request body is not valid JSON for this endpoint."))?;
    super::lab::spec_of(&body)
}

/// The cast entry of an element at its current version.
fn cast_entry(row: &Element) -> Cast {
    Cast {
        id: row.id,
        handle: row.handle.clone(),
        kind: row.kind,
        version: row.version.version,
        body: row.version.body.clone(),
        consent: row.likeness.consent(),
    }
}

/// The element's own most useful pictures for `models`: what a sheet or a check is matched to.
fn own_references(
    row: &Element,
    models: &[&looptake_core::CatalogModel],
) -> Result<Vec<String>, ApiError> {
    mention::compose(
        &format!("@{}", row.handle),
        &[cast_entry(row)],
        Target::for_models(models, 0),
    )
    .map(|composition| composition.references)
    .map_err(|_| {
        ApiError::Conflict(
            "This element is a real person's likeness whose consent was withdrawn or refused: \
             it cannot be used in new work.",
        )
    })
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SheetBody {
    /// An image model id. Default: [`SHEET_MODEL`].
    pub model: Option<String>,
    pub tier: Option<String>,
    /// A cast builder style id. Default: the first of the element's tags that is one.
    pub style: Option<String>,
    pub workspace_id: Option<WorkspaceId>,
}

/// Start a model sheet run for an element. The run's take is added to the element with
/// `POST /elements/{id}/images`.
async fn start_sheet(
    state: &AppState,
    auth: &Auth,
    row: &Element,
    request: &SheetBody,
) -> Result<Value, ApiError> {
    use looptake_core::catalog::{Catalog, ModelKind};

    let model_id = request.model.as_deref().unwrap_or(SHEET_MODEL);
    let model = Catalog::get()
        .model(model_id)
        .filter(|model| model.kind == ModelKind::Image)
        .ok_or(ApiError::Invalid(
            "`model` must be an image model from GET /models.",
        ))?;
    let style = match request.style.as_deref() {
        Some(id) => Some(style_words(id).ok_or(ApiError::Invalid(
            "`style` must be a style id from GET /elements/builder.",
        ))?),
        None => row
            .version
            .body
            .tags
            .iter()
            .find_map(|tag| style_words(tag)),
    };
    let references = own_references(row, &[model])?;
    let body = &row.version.body;
    let prompt = looptake_agent::elements::sheet_prompt(
        row.kind,
        &body.name,
        &body.description,
        style,
        references.len(),
    )
    .ok_or(ApiError::Invalid("A voice has no sheet."))?;
    let tier = request
        .tier
        .clone()
        .or_else(|| model.has_tier(SHEET_TIER).then(|| SHEET_TIER.to_owned()));
    let mut raw = json!({
        "kind": "image",
        "prompt": prompt,
        "models": [model.id],
        "tier": tier,
        "references": references,
    });
    if model
        .aspect_ratios
        .iter()
        .any(|ratio| ratio == looptake_agent::elements::SHEET_ASPECT)
    {
        raw["aspectRatio"] = json!(looptake_agent::elements::SHEET_ASPECT);
    }
    let (spec, models) = run_spec(raw)?;
    let workspace = state.store.workspace(auth.team, row.workspace_id).await?;
    common::accepts_new_work(&workspace)?;
    let run = super::lab::start(
        state,
        auth,
        workspace.id,
        &spec,
        &models,
        looptake_db::lab::PURPOSE_SHEET,
        None,
    )
    .await?;
    Ok(super::lab::run_view(&run))
}

/// Run an idempotent paid handler: replay a settled key, settle or release a claimed one.
async fn idempotent<F>(
    state: &AppState,
    auth: &Auth,
    headers: &HeaderMap,
    route: &'static str,
    raw: &Value,
    work: F,
) -> Result<Response, ApiError>
where
    F: std::future::Future<Output = Result<Value, ApiError>>,
{
    use crate::idempotency::{Claim, claim};

    let receipt = match claim(state, auth, headers, route, raw).await? {
        Claim::Replay(response) => return Ok(response),
        Claim::Claimed(receipt) => Some(receipt),
        Claim::Absent => None,
    };
    let outcome = work.await;
    super::lab::settle_receipt(state, auth, receipt, &outcome).await;
    Ok(accepted(outcome?))
}

fn parsed<T: serde::de::DeserializeOwned>(raw: &Value) -> Result<T, ApiError> {
    serde_json::from_value(raw.clone()).map_err(|error| {
        ApiError::Invalid(if error.to_string().contains("unknown field") {
            "This body names a field this endpoint does not have."
        } else {
            "The request body is not valid JSON for this endpoint."
        })
    })
}

/// `POST /elements/{id}/sheet`: render the element's model sheet on an image model. A run,
/// reserved and billed like any.
pub async fn sheet(
    State(state): State<AppState>,
    auth: Paid<crate::extract::GenerationsWrite>,
    Id(id): Id<ElementId>,
    headers: HeaderMap,
    Body(raw): Body<Value>,
) -> Result<Response, ApiError> {
    idempotent(
        &state,
        &auth,
        &headers,
        "POST /elements/{id}/sheet",
        &raw,
        async {
            let request: SheetBody = parsed(&raw)?;
            let row = reachable(&state, &auth, id).await?;
            let run = start_sheet(&state, &auth, &row, &request).await?;
            Ok(json!({ "elementId": id, "run": run }))
        },
    )
    .await
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PreviewBody {
    /// What to say. Default: the element introduces itself.
    pub text: Option<String>,
    /// For a recording: the cloning speech model. Default: the voice's, else the first that
    /// clones.
    pub model: Option<String>,
}

/// `POST /elements/{id}/voice/preview`: speak a line in the element's voice. A speech run.
pub async fn preview_voice(
    State(state): State<AppState>,
    auth: Paid<crate::extract::GenerationsWrite>,
    Id(id): Id<ElementId>,
    headers: HeaderMap,
    Body(raw): Body<Value>,
) -> Result<Response, ApiError> {
    idempotent(
        &state,
        &auth,
        &headers,
        "POST /elements/{id}/voice/preview",
        &raw,
        async {
            let request: PreviewBody = parsed(&raw)?;
            let row = reachable(&state, &auth, id).await?;
            if !looptake_core::consent::permits_new_render(row.likeness.consent()) {
                return Err(ApiError::Conflict(
                    "This element's consent was withdrawn or refused: it cannot speak in new work.",
                ));
            }
            let body = &row.version.body;
            let voice = body.voice.as_ref().ok_or(ApiError::Conflict(
                "This element has no voice: give it one with PATCH /elements/{id}.",
            ))?;
            let text = match request.text.as_deref().map(str::trim) {
                Some(text) if !text.is_empty() => text.to_owned(),
                _ => format!("Hello. I am {}.", body.name),
            };
            if text.chars().count() > MAX_PREVIEW_CHARS {
                return Err(ApiError::Invalid("`text` is longer than 300 characters."));
            }
            let raw = match voice {
                ElementVoice::Stock { model, voice } => json!({
                    "kind": "speech", "prompt": text, "models": [model], "voice": voice,
                }),
                ElementVoice::Clone { sample_url, model } => {
                    let model = request
                        .model
                        .clone()
                        .or_else(|| model.clone())
                        .or_else(|| {
                            looptake_core::element::cloning_models()
                                .next()
                                .map(|model| model.id.clone())
                        })
                        .ok_or(ApiError::Unavailable(
                            "No speech model in the catalog clones a voice.",
                        ))?;
                    json!({
                        "kind": "speech", "prompt": text, "models": [model],
                        "voiceUrl": sample_url,
                    })
                }
            };
            let (spec, models) = run_spec(raw)?;
            let workspace = state.store.workspace(auth.team, row.workspace_id).await?;
            common::accepts_new_work(&workspace)?;
            let run = super::lab::start(
                &state,
                &auth,
                workspace.id,
                &spec,
                &models,
                looptake_db::lab::PURPOSE_RUN,
                None,
            )
            .await?;
            Ok(json!({ "elementId": id, "run": super::lab::run_view(&run) }))
        },
    )
    .await
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FromBuilder {
    pub name: Option<String>,
    pub handle: Option<String>,
    #[serde(default)]
    pub brief: RawBrief,
    pub model: Option<String>,
    pub tier: Option<String>,
    pub workspace_id: Option<WorkspaceId>,
}

/// `POST /elements/from-builder`: a new invented character from the cast builder's menus, and a
/// run that renders its model sheet.
pub async fn from_builder(
    State(state): State<AppState>,
    auth: Paid<crate::extract::GenerationsWrite>,
    headers: HeaderMap,
    Body(raw): Body<Value>,
) -> Result<Response, ApiError> {
    idempotent(&state, &auth, &headers, "POST /elements/from-builder", &raw, async {
        let request: FromBuilder = parsed(&raw)?;
        let brief = Brief::parse(&request.brief).map_err(|error| match error {
            looptake_core::element::builder::BriefError::TooManyFeatures => {
                ApiError::Invalid("`brief.features` takes at most 4 choices.")
            }
            looptake_core::element::builder::BriefError::Notes => {
                ApiError::Invalid("`brief.notes` is at most 400 characters.")
            }
            looptake_core::element::builder::BriefError::Choice(_) => ApiError::Invalid(
                "A `brief` field is not one of its menu's choices: GET /elements/builder lists \
                 them.",
            ),
        })?;
        let handle = handle_of(request.handle.as_deref())?;
        let workspace = common::workspace(&state, &auth, request.workspace_id).await?;
        common::accepts_new_work(&workspace)?;
        let prepared = prepare(
            &state,
            &auth,
            workspace.id,
            ElementKind::Character,
            SubjectKind::Synthetic,
            None,
            &headers,
        )
        .await?;
        let row = save(
            &state,
            &auth,
            workspace.id,
            prepared,
            ElementKind::Character,
            handle,
            ElementBody {
                name: request.name.unwrap_or_default(),
                description: brief.description(),
                tags: brief.tags(),
                ..ElementBody::default()
            },
            Origin::Builder,
            String::new(),
        )
        .await?;
        let sheet = SheetBody {
            model: request.model,
            tier: request.tier,
            style: Some(brief.style.id.to_owned()),
            workspace_id: None,
        };
        match start_sheet(&state, &auth, &row, &sheet).await {
            Ok(run) => Ok(json!({ "element": element_view(&row), "run": run })),
            Err(error) => {
                // No half-made character: a retry starts clean.
                if let Err(cleanup) = state.store.delete_element(auth.team, row.id).await {
                    tracing::warn!(?cleanup, element = %row.id, "a builder element outlived its sheet");
                }
                Err(error)
            }
        }
    })
    .await
}

// ── model-backed makers ─────────────────────────────────────────────────────

/// Record a model call's receipt as usage.
async fn charge(
    state: &AppState,
    auth: &Auth,
    feature: &'static str,
    meter: &looptake_providers::Metered<'_>,
) {
    common::record_language_model(state, auth.team, feature, meter.spent_usd(), meter.calls())
        .await;
}

fn unavailable(error: &looptake_agent::error::AgentError) -> ApiError {
    tracing::warn!(%error, "an element model call failed");
    ApiError::Unavailable("The model did not answer. Try again in a moment.")
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FromPrompt {
    pub prompt: Option<String>,
    pub kind: Option<String>,
    pub handle: Option<String>,
    pub workspace_id: Option<WorkspaceId>,
}

/// `POST /elements/from-prompt`: a model designs an invented element from a sentence: name,
/// description, persona and tags. Render its sheet next with `POST /elements/{id}/sheet`.
pub async fn from_prompt(
    State(state): State<AppState>,
    auth: Paid<crate::extract::GenerationsWrite>,
    headers: HeaderMap,
    Body(body): Body<FromPrompt>,
) -> Result<Response, ApiError> {
    let idea = common::required_text(
        body.prompt.as_deref(),
        MAX_IDEA_CHARS,
        "`prompt` is required.",
        "`prompt` is longer than 2,000 characters.",
    )?;
    let asked = body
        .kind
        .as_deref()
        .map(|kind| ElementKind::parse(kind).map_err(invalid))
        .transpose()?;
    if asked == Some(ElementKind::Voice) {
        return Err(ApiError::Invalid(
            "A voice is made from a speech model or a recording: POST /elements.",
        ));
    }
    let handle = handle_of(body.handle.as_deref())?;
    let workspace = common::workspace(&state, &auth, body.workspace_id).await?;
    common::require_usage(&state, auth.team).await?;
    let meter = looptake_providers::Metered::new(state.chat.as_ref());
    let draft = looptake_agent::elements::write_element(&meter, &idea, asked).await;
    charge(&state, &auth, "elements.from_prompt", &meter).await;
    let draft = draft.map_err(|error| unavailable(&error))?;
    let kind = asked.unwrap_or_else(|| draft.kind_or(ElementKind::Character));
    let prepared = prepare(
        &state,
        &auth,
        workspace.id,
        kind,
        SubjectKind::Synthetic,
        None,
        &headers,
    )
    .await?;
    let row = save(
        &state,
        &auth,
        workspace.id,
        prepared,
        kind,
        handle,
        ElementBody {
            name: draft.name,
            description: draft.description,
            persona: draft.persona,
            tags: draft.tags,
            ..ElementBody::default()
        },
        Origin::Prompt,
        String::new(),
    )
    .await?;
    Ok(created(element_view(&row)))
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FromPhotos {
    pub photos: Option<Vec<String>>,
    pub kind: Option<String>,
    pub name: Option<String>,
    pub handle: Option<String>,
    pub subject: Option<String>,
    pub consent: Option<consent::Attestation>,
    pub workspace_id: Option<WorkspaceId>,
}

/// `POST /elements/from-photos`: 1 to 20 photos of one subject. A vision model ranks them for
/// sharpness, angle and what hides the subject; the best of each view become the element's
/// identity pack, and its description is written from them. A real person's photos need an
/// attestation, as an influencer's do.
pub async fn from_photos(
    State(state): State<AppState>,
    auth: Paid<crate::extract::GenerationsWrite>,
    headers: HeaderMap,
    Body(body): Body<FromPhotos>,
) -> Result<Response, ApiError> {
    use looptake_agent::elements::{MAX_PHOTOS, pick_views, rank_photos};

    let photos = body
        .photos
        .unwrap_or_default()
        .iter()
        .map(|url| common::web_url(url, "photos"))
        .collect::<Result<Vec<_>, _>>()?;
    if photos.is_empty() || photos.len() > MAX_PHOTOS {
        return Err(ApiError::Invalid("`photos` takes 1 to 20 picture URLs."));
    }
    let kind = match body.kind.as_deref() {
        None => ElementKind::Character,
        Some(kind) => ElementKind::parse(kind)
            .ok()
            .filter(|kind| kind.is_visual() && *kind != ElementKind::Style)
            .ok_or(ApiError::Invalid(
                "`kind` must be character, location, prop, product or outfit.",
            ))?,
    };
    let name = common::required_text(
        body.name.as_deref(),
        looptake_core::element::MAX_NAME,
        "`name` is required.",
        "`name` is longer than 80 characters.",
    )?;
    let handle = handle_of(body.handle.as_deref())?;
    let subject = consent::subject(body.subject.as_deref())?;
    let workspace = common::workspace(&state, &auth, body.workspace_id).await?;
    // The attestation first, so photos of a real person with no release cost nothing.
    let prepared = prepare(
        &state,
        &auth,
        workspace.id,
        kind,
        subject,
        body.consent.as_ref(),
        &headers,
    )
    .await?;
    common::require_usage(&state, auth.team).await?;
    let meter = looptake_providers::Metered::new(state.chat.as_ref());
    let ranking = rank_photos(&meter, kind, &photos).await;
    charge(&state, &auth, "elements.from_photos", &meter).await;
    let ranking = ranking.map_err(|error| unavailable(&error))?;
    let images = pick_views(kind, &photos, &ranking);
    if images.is_empty() {
        return Err(ApiError::Invalid(
            "None of the photos is usable: send sharp photos with the subject clear and alone.",
        ));
    }
    let row = save(
        &state,
        &auth,
        workspace.id,
        prepared,
        kind,
        handle,
        ElementBody {
            name,
            description: ranking.description.clone(),
            images,
            ..ElementBody::default()
        },
        Origin::Photos,
        String::new(),
    )
    .await?;
    Ok(created(json!({
        "element": element_view(&row),
        "ranking": ranking.photos,
    })))
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FromProduct {
    pub url: Option<String>,
    pub name: Option<String>,
    pub handle: Option<String>,
    pub workspace_id: Option<WorkspaceId>,
}

/// `POST /elements/from-product`: a product element from its page. The element exists at once,
/// named by its page's address; a job reads the page (its title, pictures and words) and writes
/// version 2. Poll `GET /elements/{id}`. Billed from the model's receipt.
pub async fn from_product(
    State(state): State<AppState>,
    auth: Paid<crate::extract::GenerationsWrite>,
    headers: HeaderMap,
    Body(body): Body<FromProduct>,
) -> Result<Response, ApiError> {
    let url = common::web_url(
        body.url
            .as_deref()
            .ok_or(ApiError::Invalid("`url` is required: the product page."))?,
        "url",
    )?;
    let given = body
        .name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned);
    if given
        .as_deref()
        .is_some_and(|name| name.chars().count() > looptake_core::element::MAX_NAME)
    {
        return Err(ApiError::Invalid("`name` is longer than 80 characters."));
    }
    let handle = handle_of(body.handle.as_deref())?;
    let workspace = common::workspace(&state, &auth, body.workspace_id).await?;
    common::accepts_new_work(&workspace)?;
    common::require_usage(&state, auth.team).await?;
    let placeholder = given.clone().unwrap_or_else(|| {
        url::Url::parse(&url)
            .ok()
            .and_then(|parsed| parsed.host_str().map(str::to_owned))
            .unwrap_or_else(|| "Product".to_owned())
    });
    let prepared = prepare(
        &state,
        &auth,
        workspace.id,
        ElementKind::Product,
        SubjectKind::Synthetic,
        None,
        &headers,
    )
    .await?;
    let row = save(
        &state,
        &auth,
        workspace.id,
        prepared,
        ElementKind::Product,
        handle,
        ElementBody {
            name: placeholder,
            tags: vec!["product".to_owned()],
            ..ElementBody::default()
        },
        Origin::Product,
        format!("Reading {url}."),
    )
    .await?;
    let job = crate::jobs::element_product(
        looptake_core::JobId::generate(state.entropy.as_ref()),
        workspace.id,
        row.id,
        &url,
        given.as_deref(),
    );
    state.store.enqueue(auth.team, job).await?;
    Ok(accepted(json!({
        "element": element_view(&row),
        "status": "reading",
        "statusUrl": state.api_url(&format!("/elements/{}", row.id)),
    })))
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FromScript {
    pub script: Option<String>,
    pub workspace_id: Option<WorkspaceId>,
}

/// `POST /elements/from-script`: the characters, locations and props a script needs, proposed
/// as elements and saved by nobody. Each proposal is a `POST /elements` body with a free handle;
/// one whose handle the workspace has already names it in `existingId`.
pub async fn from_script(
    State(state): State<AppState>,
    auth: Paid<crate::extract::GenerationsWrite>,
    Body(body): Body<FromScript>,
) -> Result<Response, ApiError> {
    let script = common::required_text(
        body.script.as_deref(),
        MAX_SCRIPT_CHARS,
        "`script` is required.",
        "`script` is longer than 20,000 characters.",
    )?;
    let workspace = common::workspace(&state, &auth, body.workspace_id).await?;
    let existing = state
        .store
        .list_elements(auth.team, workspace.id, ElementQuery::default())
        .await?;
    common::require_usage(&state, auth.team).await?;
    let meter = looptake_providers::Metered::new(state.chat.as_ref());
    let drafts = looptake_agent::elements::extract_cast(&meter, &script).await;
    charge(&state, &auth, "elements.from_script", &meter).await;
    let drafts = drafts.map_err(|error| unavailable(&error))?;

    let mut taken: Vec<String> = existing
        .iter()
        .map(|row| row.handle.as_str().to_owned())
        .collect();
    let mut proposals = Vec::with_capacity(drafts.len());
    for (kind, draft) in drafts {
        let same = existing.iter().find(|row| {
            row.kind == kind
                && (row.version.body.name.eq_ignore_ascii_case(&draft.name)
                    || row.handle == Handle::suggest(&draft.name))
        });
        let handle = match same {
            Some(row) => row.handle.clone(),
            None => looptake_agent::elements::free_handle(&draft.name, &taken),
        };
        taken.push(handle.as_str().to_owned());
        proposals.push(json!({
            "kind": kind,
            "handle": handle.as_str(),
            "name": draft.name,
            "description": draft.description,
            "persona": draft.persona,
            "tags": draft.tags,
            "existingId": same.map(|row| row.id),
        }));
    }
    Ok(ok(json!({ "proposals": proposals })))
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CheckBody {
    pub image_url: Option<String>,
}

/// `POST /elements/{id}/check`: how close a take is to the element's identity, scored 0 to 100
/// by a vision model from the element's own pictures.
pub async fn check(
    State(state): State<AppState>,
    auth: Paid<crate::extract::GenerationsWrite>,
    Id(id): Id<ElementId>,
    Body(body): Body<CheckBody>,
) -> Result<Response, ApiError> {
    use looptake_core::catalog::{Catalog, DEFAULT_IMAGE_MODEL};

    let take = common::web_url(
        body.image_url
            .as_deref()
            .ok_or(ApiError::Invalid("`imageUrl` is required."))?,
        "imageUrl",
    )?;
    let row = reachable(&state, &auth, id).await?;
    let model = Catalog::get()
        .model(DEFAULT_IMAGE_MODEL)
        .ok_or(ApiError::Unavailable("The default image model is missing."))?;
    let identity: Vec<String> = own_references(&row, &[model])?;
    if identity.is_empty() {
        return Err(ApiError::Conflict(
            "This element has no pictures to check against: add a sheet or photos first.",
        ));
    }
    common::require_usage(&state, auth.team).await?;
    let meter = looptake_providers::Metered::new(state.chat.as_ref());
    let likeness = looptake_agent::elements::check_likeness(
        &meter,
        row.kind,
        &row.version.body.name,
        &identity,
        &take,
    )
    .await;
    charge(&state, &auth, "elements.check", &meter).await;
    let likeness = likeness.map_err(|error| unavailable(&error))?;
    Ok(ok(json!({
        "elementId": id,
        "version": row.version.version,
        "score": likeness.score,
        "consistent": likeness.score >= CONSISTENT_SCORE,
        "differences": likeness.differences,
        "identity": identity,
    })))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use looptake_core::ChatTask;
    use looptake_providers::FakeChatProvider;
    use serde_json::json;

    use crate::testing::Harness;

    async fn make(harness: &Harness, body: serde_json::Value) -> serde_json::Value {
        let reply = harness.post("/api/v1/elements", body).await;
        assert_eq!(reply.status, 201, "{:?}", reply.body());
        reply.data()
    }

    fn mina() -> serde_json::Value {
        json!({
            "kind": "character", "name": "Mina", "subject": "synthetic",
            "description": "A woman in a yellow raincoat.",
            "images": [
                { "url": "https://cdn.example.com/mina-sheet.png", "view": "sheet" },
                { "url": "https://cdn.example.com/mina-front.png", "view": "front" },
                { "url": "https://cdn.example.com/mina-34.png", "view": "three_quarter" },
                { "url": "https://cdn.example.com/mina-back.png", "view": "back" },
            ],
        })
    }

    #[tokio::test]
    async fn an_element_is_saved_edited_in_versions_and_deleted() {
        let harness = Harness::new().await;
        let made = make(&harness, mina()).await;
        assert_eq!(made["handle"], "mina");
        assert_eq!(made["mention"], "@mina");
        assert_eq!(made["version"], 1);
        assert_eq!(made["cover"], "https://cdn.example.com/mina-front.png");
        let id = made["id"].as_str().expect("id").to_owned();

        let edited = harness
            .patch(
                &format!("/api/v1/elements/{id}"),
                json!({ "persona": "Dry and kind.", "basedOn": 1, "note": "A persona." }),
            )
            .await;
        assert_eq!(edited.status, 200, "{:?}", edited.body());
        assert_eq!(edited.data()["version"], 2);
        assert_eq!(edited.data()["persona"], "Dry and kind.");
        assert_eq!(
            edited.data()["description"],
            "A woman in a yellow raincoat."
        );

        let stale = harness
            .patch(
                &format!("/api/v1/elements/{id}"),
                json!({ "persona": "Loud.", "basedOn": 1 }),
            )
            .await;
        assert_eq!(stale.status, 409, "a stale edit is refused");

        let first = harness
            .get(&format!("/api/v1/elements/{id}/versions/1"))
            .await;
        assert_eq!(first.data()["persona"], "", "version 1 is unchanged");
        let history = harness
            .get(&format!("/api/v1/elements/{id}/versions"))
            .await;
        assert_eq!(history.data().as_array().map(Vec::len), Some(2));

        let restored = harness
            .patch(
                &format!("/api/v1/elements/{id}"),
                json!({ "restoreVersion": 1 }),
            )
            .await;
        assert_eq!(restored.data()["version"], 3);
        assert_eq!(restored.data()["persona"], "");
        assert_eq!(restored.data()["note"], "Restored version 1.");

        let renamed = harness
            .patch(
                &format!("/api/v1/elements/{id}"),
                json!({ "handle": "@Mina_P" }),
            )
            .await;
        assert_eq!(renamed.data()["handle"], "mina_p");
        assert_eq!(renamed.data()["version"], 3, "a rename is not a version");

        let listed = harness.get("/api/v1/elements?kind=character&q=rain").await;
        assert_eq!(listed.data().as_array().map(Vec::len), Some(1));
        let none = harness.get("/api/v1/elements?kind=prop").await;
        assert_eq!(none.data().as_array().map(Vec::len), Some(0));

        let gone = harness.delete(&format!("/api/v1/elements/{id}")).await;
        assert_eq!(gone.status, 200);
        assert_eq!(
            harness.get(&format!("/api/v1/elements/{id}")).await.status,
            404
        );
    }

    #[tokio::test]
    async fn handles_are_unique_and_a_free_one_is_picked_from_the_name() {
        let harness = Harness::new().await;
        make(&harness, mina()).await;
        let second = make(&harness, mina()).await;
        assert_eq!(second["handle"], "mina_2");
        let taken = harness
            .post(
                "/api/v1/elements",
                json!({ "kind": "prop", "name": "Mug", "handle": "mina" }),
            )
            .await;
        assert_eq!(taken.status, 409);
        assert!(taken.message().contains("handle"), "{}", taken.message());
        let bad = harness
            .post(
                "/api/v1/elements",
                json!({ "kind": "prop", "name": "Mug", "handle": "1mug" }),
            )
            .await;
        assert_eq!(bad.status, 400);
    }

    #[tokio::test]
    async fn a_character_must_say_whether_it_is_a_real_person() {
        let harness = Harness::new().await;
        let unstated = harness
            .post(
                "/api/v1/elements",
                json!({ "kind": "character", "name": "Ada" }),
            )
            .await;
        assert_eq!(
            unstated.status, 400,
            "unstated is a real person, who needs consent"
        );
        let place = make(&harness, json!({ "kind": "location", "name": "Kitchen" })).await;
        assert_eq!(place["subject"], "synthetic");
        let invented = make(
            &harness,
            json!({ "kind": "character", "name": "Ada", "subject": "synthetic" }),
        )
        .await;
        assert_eq!(invented["consentStatus"], "not_required");
        let consent = harness
            .post(
                &format!(
                    "/api/v1/elements/{}/consent",
                    invented["id"].as_str().expect("id")
                ),
                json!({ "action": "withdraw", "statement": "No." }),
            )
            .await;
        assert_eq!(consent.status, 409, "an invented character has no consent");
    }

    #[tokio::test]
    async fn a_prompt_resolves_to_names_a_block_and_the_views_a_model_takes() {
        let harness = Harness::new().await;
        let mina = make(&harness, mina()).await;
        make(
            &harness,
            json!({
                "kind": "location", "name": "The kitchen", "handle": "kitchen",
                "description": "A tiled kitchen at night.",
                "images": [{ "url": "https://cdn.example.com/kitchen.png", "view": "wide" }],
            }),
        )
        .await;
        let video = looptake_core::Catalog::get()
            .of_kind(looptake_core::catalog::ModelKind::Video)
            .find(|model| model.accepts("reference") && model.max_references == 4)
            .expect("a video model with four references");
        let resolved = harness
            .post(
                "/api/v1/elements/resolve",
                json!({
                    "prompt": "@mina in @kitchen meets @ghost, \\@home",
                    "models": [video.id],
                    "references": ["https://cdn.example.com/mine.png"],
                }),
            )
            .await;
        assert_eq!(resolved.status, 200, "{:?}", resolved.body());
        let data = resolved.data();
        let prompt = data["prompt"].as_str().expect("prompt");
        assert!(
            prompt.starts_with("Mina in The kitchen meets @ghost, @home"),
            "{prompt}"
        );
        assert!(
            prompt.contains("- Mina (character, reference images 2 and 4)"),
            "{prompt}"
        );
        assert_eq!(data["unknown"], json!(["ghost"]));
        assert_eq!(
            data["references"],
            json!([
                "https://cdn.example.com/mine.png",
                "https://cdn.example.com/mina-front.png",
                "https://cdn.example.com/kitchen.png",
                "https://cdn.example.com/mina-34.png",
            ])
        );

        // A pinned version renders as it was.
        let id = mina["id"].as_str().expect("id");
        harness
            .patch(
                &format!("/api/v1/elements/{id}"),
                json!({ "description": "A woman in a green coat." }),
            )
            .await;
        let pinned = harness
            .post(
                "/api/v1/elements/resolve",
                json!({ "prompt": "@mina", "kind": "image", "pins": { "mina": 1 } }),
            )
            .await;
        assert!(
            pinned.data()["prompt"]
                .as_str()
                .is_some_and(|p| p.contains("yellow raincoat")),
            "{:?}",
            pinned.body()
        );
        assert_eq!(pinned.data()["elements"][0]["version"], 1);
        let current = harness
            .post(
                "/api/v1/elements/resolve",
                json!({ "prompt": "@mina", "kind": "image" }),
            )
            .await;
        assert_eq!(current.data()["elements"][0]["version"], 2);
        assert_eq!(
            current.data()["elements"][0]["references"][0]["view"],
            "sheet"
        );
    }

    #[tokio::test]
    async fn a_lab_run_resolves_its_mentions() {
        let harness = Harness::new().await;
        make(&harness, mina()).await;
        let run = harness
            .post(
                "/api/v1/lab/runs",
                json!({
                    "kind": "image", "prompt": "@mina waves",
                    "models": ["google/gemini-3.1-flash-image"],
                }),
            )
            .await;
        assert_eq!(run.status, 202, "{:?}", run.body());
        let data = run.data();
        assert!(
            data["prompt"]
                .as_str()
                .is_some_and(|p| p.starts_with("Mina waves\n\nElements:")),
            "{data}"
        );
        assert_eq!(
            data["params"]["references"][0],
            "https://cdn.example.com/mina-sheet.png"
        );
        let speech = harness
            .post(
                "/api/v1/lab/runs",
                json!({ "kind": "speech", "prompt": "Hi @mina", "models": ["hexgrad/kokoro-82m"] }),
            )
            .await;
        assert_eq!(speech.status, 202, "{:?}", speech.body());
        assert_eq!(
            speech.data()["prompt"],
            "Hi @mina",
            "speech is said as written"
        );
    }

    #[tokio::test]
    async fn a_sheet_is_a_run_with_the_elements_own_views_and_a_take_is_added() {
        let harness = Harness::new().await;
        let made = make(&harness, mina()).await;
        let id = made["id"].as_str().expect("id");
        let reply = harness
            .post(
                &format!("/api/v1/elements/{id}/sheet"),
                json!({ "style": "anime" }),
            )
            .await;
        assert_eq!(reply.status, 202, "{:?}", reply.body());
        let run = &reply.data()["run"];
        assert_eq!(run["purpose"], "sheet");
        assert_eq!(run["items"][0]["model"], super::SHEET_MODEL);
        let prompt = run["prompt"].as_str().expect("prompt");
        assert!(
            prompt.starts_with("A professional character model sheet"),
            "{prompt}"
        );
        assert!(prompt.contains("the name \"Mina\""), "{prompt}");
        assert!(
            prompt.contains("Style: clean modern anime style"),
            "{prompt}"
        );
        assert_eq!(
            run["params"]["references"][0],
            "https://cdn.example.com/mina-sheet.png"
        );

        let added = harness
            .post(
                &format!("/api/v1/elements/{id}/images"),
                json!({ "url": "https://cdn.example.com/new-sheet.png", "replace": true }),
            )
            .await;
        assert_eq!(added.status, 200, "{:?}", added.body());
        let images = added.data()["images"].clone();
        assert_eq!(images[0]["url"], "https://cdn.example.com/new-sheet.png");
        assert_eq!(
            images
                .as_array()
                .map(|all| all.iter().filter(|i| i["view"] == "sheet").count()),
            Some(1)
        );

        let voice = make(
            &harness,
            json!({
                "kind": "voice", "name": "Narrator", "subject": "synthetic",
                "voice": { "model": "hexgrad/kokoro-82m", "voice": "af_heart" },
            }),
        )
        .await;
        let no_sheet = harness
            .post(
                &format!(
                    "/api/v1/elements/{}/sheet",
                    voice["id"].as_str().expect("id")
                ),
                json!({}),
            )
            .await;
        assert_eq!(no_sheet.status, 400);
        let preview = harness
            .post(
                &format!(
                    "/api/v1/elements/{}/voice/preview",
                    voice["id"].as_str().expect("id")
                ),
                json!({}),
            )
            .await;
        assert_eq!(preview.status, 202, "{:?}", preview.body());
        assert_eq!(preview.data()["run"]["prompt"], "Hello. I am Narrator.");
        let silent = harness
            .post(&format!("/api/v1/elements/{id}/voice/preview"), json!({}))
            .await;
        assert_eq!(silent.status, 409, "Mina has no voice");
    }

    #[tokio::test]
    async fn the_starters_are_copied_with_free_handles_and_the_builder_casts_a_character() {
        let harness = Harness::new().await;
        let starters = harness.get("/api/v1/elements/starters").await;
        assert!(starters.data().as_array().is_some_and(|all| all.len() >= 6));
        let first = harness
            .post("/api/v1/elements/starters/loopy", json!({}))
            .await;
        assert_eq!(first.status, 201, "{:?}", first.body());
        assert_eq!(first.data()["origin"], "starter");
        let second = harness
            .post("/api/v1/elements/starters/loopy", json!({}))
            .await;
        assert_eq!(second.data()["handle"], "loopy_2");
        assert_eq!(
            harness
                .post("/api/v1/elements/starters/nobody", json!({}))
                .await
                .status,
            404
        );

        let menus = harness.get("/api/v1/elements/builder").await;
        assert_eq!(menus.data()["menus"][0]["id"], "species");
        let cast = harness
            .post(
                "/api/v1/elements/from-builder",
                json!({
                    "name": "Vera",
                    "brief": { "look": "feminine", "age": "30s", "style": "clay", "features": ["freckles"] },
                }),
            )
            .await;
        assert_eq!(cast.status, 202, "{:?}", cast.body());
        assert_eq!(cast.data()["element"]["origin"], "builder");
        assert!(
            cast.data()["element"]["description"]
                .as_str()
                .is_some_and(|d| d.starts_with("A woman in their thirties."))
        );
        assert!(
            cast.data()["run"]["prompt"]
                .as_str()
                .is_some_and(|p| p.contains("Style: claymation"))
        );
        let wrong = harness
            .post(
                "/api/v1/elements/from-builder",
                json!({ "name": "X", "brief": { "era": "2300s" } }),
            )
            .await;
        assert_eq!(wrong.status, 400);
    }

    #[tokio::test]
    async fn a_script_proposes_its_cast_and_names_what_exists() {
        let chat = Arc::new(FakeChatProvider::new());
        chat.push_json(
            ChatTask::ScriptWriting,
            json!({
                "characters": [
                    { "kind": "character", "name": "Mina", "description": "A tall woman.", "persona": "Calm.", "tags": [] },
                ],
                "locations": [
                    { "kind": "location", "name": "Kitchen", "description": "A small kitchen.", "persona": "", "tags": [] },
                ],
                "props": [
                    { "kind": "prop", "name": "Red mug", "description": "A red mug.", "persona": "", "tags": [] },
                ],
            }),
        );
        let harness = Harness::new().await.with_chat(Arc::clone(&chat) as _);
        let mina = make(&harness, mina()).await;
        let reply = harness
            .post(
                "/api/v1/elements/from-script",
                json!({ "script": "INT. KITCHEN - NIGHT\nMINA pours tea into the RED MUG." }),
            )
            .await;
        assert_eq!(reply.status, 200, "{:?}", reply.body());
        let proposals = reply.data()["proposals"].clone();
        assert_eq!(proposals[0]["existingId"], mina["id"]);
        assert_eq!(proposals[1]["handle"], "kitchen");
        assert_eq!(proposals[2]["handle"], "red_mug");
        assert_eq!(proposals[2]["kind"], "prop");
    }

    #[tokio::test]
    async fn a_product_page_is_read_by_a_job() {
        let harness = Harness::new().await;
        let reply = harness
            .post(
                "/api/v1/elements/from-product",
                json!({ "url": "https://shop.example/thermo" }),
            )
            .await;
        assert_eq!(reply.status, 202, "{:?}", reply.body());
        let element = reply.data()["element"].clone();
        assert_eq!(element["name"], "shop.example");
        assert_eq!(element["kind"], "product");
        assert_eq!(element["origin"], "product");
        let queued = harness.store.queued_jobs();
        assert!(
            queued
                .iter()
                .any(|(_, job)| job.kind == crate::jobs::ELEMENT_PRODUCT
                    && job.payload["elementId"] == element["id"]),
            "{queued:?}"
        );
        let bad = harness
            .post("/api/v1/elements/from-product", json!({ "url": "ftp://x" }))
            .await;
        assert_eq!(bad.status, 400);
    }

    #[tokio::test]
    async fn photos_become_an_identity_pack_and_a_take_is_checked() {
        let chat = Arc::new(FakeChatProvider::new());
        chat.push_json(
            ChatTask::ScriptWriting,
            json!({
                "photos": [
                    { "index": 1, "view": "three_quarter", "sharpness": 8, "occlusion": 1, "oneSubject": true, "note": "" },
                    { "index": 2, "view": "front", "sharpness": 9, "occlusion": 0, "oneSubject": true, "note": "" },
                    { "index": 3, "view": "front", "sharpness": 2, "occlusion": 9, "oneSubject": false, "note": "blurred" },
                ],
                "description": "A matte black thermos with a cork lid.",
            }),
        );
        chat.push_json(
            ChatTask::ScriptWriting,
            json!({ "score": 64, "differences": ["The lid is steel, not cork"] }),
        );
        let harness = Harness::new().await.with_chat(Arc::clone(&chat) as _);
        let reply = harness
            .post(
                "/api/v1/elements/from-photos",
                json!({
                    "name": "Thermos", "kind": "product",
                    "photos": [
                        "https://cdn.example.com/t1.jpg",
                        "https://cdn.example.com/t2.jpg",
                        "https://cdn.example.com/t3.jpg",
                    ],
                }),
            )
            .await;
        assert_eq!(reply.status, 201, "{:?}", reply.body());
        let element = reply.data()["element"].clone();
        assert_eq!(
            element["description"],
            "A matte black thermos with a cork lid."
        );
        assert_eq!(
            element["images"][0]["url"],
            "https://cdn.example.com/t2.jpg"
        );
        assert_eq!(element["images"][0]["view"], "front");
        assert_eq!(
            element["images"].as_array().map(Vec::len),
            Some(2),
            "the blurred one is out"
        );

        let id = element["id"].as_str().expect("id");
        let check = harness
            .post(
                &format!("/api/v1/elements/{id}/check"),
                json!({ "imageUrl": "https://cdn.example.com/take.png" }),
            )
            .await;
        assert_eq!(check.status, 200, "{:?}", check.body());
        assert_eq!(check.data()["score"], 64);
        assert_eq!(check.data()["consistent"], false);

        let person = harness
            .post(
                "/api/v1/elements/from-photos",
                json!({ "name": "Ada", "photos": ["https://cdn.example.com/a.jpg"] }),
            )
            .await;
        assert_eq!(
            person.status, 400,
            "a real person's photos need consent, before any model call"
        );
        assert_eq!(chat.calls().len(), 2);
    }
}
