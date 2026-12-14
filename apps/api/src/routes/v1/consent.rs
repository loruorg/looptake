//! Consent to build a likeness of a real person: the artefact upload, the attestation, and the
//! withdrawal that stops a likeness being used again.
//!
//! This records the customer's attestation; it does not verify the subject. Artefacts are
//! uploaded through a presigned `PUT` with a signed length (never inline, so they stay out of
//! `idempotency_keys`), and [`verify`] reads them back once to record their SHA-256.

use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use looptake_core::{ArtefactKind, ConsentAction, InfluencerId, SubjectKind, WorkspaceId};
use looptake_db::influencers::consent::ConsentTarget;
use sha2::Digest as _;

use crate::crypto::hex;
use crate::envelope::{created, ok};
use crate::error::ApiError;
use crate::extract::{Auth, Body, Id, Scoped};
use crate::routes::{common, view};
use crate::state::AppState;

/// The longest statement this API will store.
///
/// Generous, because it carries the actual terms (licence period, territory, campaign).
const MAX_STATEMENT: usize = 2_000;

/// The longest subject name.
const MAX_SUBJECT_NAME: usize = 120;

/// The largest artefact this API will accept, in bytes.
///
/// 32 MiB: bounded by the one in-handler read in [`verify`]. Signed into the upload URL, so the
/// bucket refuses a body of any other length.
const MAX_ARTEFACT_BYTES: u64 = 32 * 1024 * 1024;

/// How long an artefact upload URL is good for.
///
/// Thirty minutes (`Ttl::DEFAULT_PUT`), so a URL left open overnight is not a standing write grant
/// to an evidentiary prefix.
fn upload_ttl() -> looptake_storage::Ttl {
    looptake_storage::Ttl::for_put()
}

/// `POST /influencers/consent-artefacts` — mint a URL to upload a release or a recorded statement.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MintArtefact {
    pub kind: Option<String>,
    pub filename: Option<String>,
    pub bytes: Option<u64>,
    pub workspace_id: Option<WorkspaceId>,
}

/// The artefact half of an attestation: which object, and what the customer says it is.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtefactRef {
    pub id: Option<uuid::Uuid>,
    pub filename: Option<String>,
    pub kind: Option<String>,
}

/// The attestation itself, as both `POST /influencers` and `POST /influencers/{id}/consent`
/// carry it.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attestation {
    pub subject_name: Option<String>,
    pub statement: Option<String>,
    pub artefact: Option<ArtefactRef>,
}

/// `POST /influencers/{id}/consent` — record a decision about a likeness that already exists.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordConsent {
    pub action: Option<String>,
    pub subject_name: Option<String>,
    pub statement: Option<String>,
    pub artefact: Option<ArtefactRef>,
}

/// An artefact that has been proved to exist, measured and digested.
///
/// Constructed only by [`verify`].
#[derive(Debug, Clone)]
pub struct VerifiedArtefact {
    pub key: String,
    pub kind: ArtefactKind,
    pub bytes: i64,
    pub sha256: String,
}

/// What the customer said about the subject, resolved to the strict default when they said nothing.
///
/// # Errors
///
/// [`ApiError::Invalid`] for a value that is neither spelling. A near miss such as `"realperson"`
/// is refused, never folded into the permissive branch.
pub fn subject(value: Option<&str>) -> Result<SubjectKind, ApiError> {
    match value.map(str::trim).filter(|value| !value.is_empty()) {
        None => Ok(SubjectKind::UNSTATED),
        Some(raw) => SubjectKind::parse(raw).map_err(|_| {
            ApiError::Invalid(
                "`subject` must be `synthetic` for a wholly invented character, or `real_person` \
                 for a likeness of a real human being.",
            )
        }),
    }
}

/// `POST /influencers/consent-artefacts` — 201 with an upload URL.
///
/// No usage and no row: an artefact means nothing until an attestation points at it.
pub async fn mint_artefact(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::InfluencersWrite>,
    Body(body): Body<MintArtefact>,
) -> Result<Response, ApiError> {
    let kind = ArtefactKind::parse(body.kind.as_deref().unwrap_or_default()).map_err(|_| {
        ApiError::Invalid("`kind` must be `written_release` or `recorded_statement`.")
    })?;
    let filename = filename_for(kind, body.filename.as_deref())?;
    let bytes = match body.bytes {
        Some(bytes) if bytes > 0 && bytes <= MAX_ARTEFACT_BYTES => bytes,
        _ => {
            return Err(ApiError::Invalid(
                "`bytes` is required and must be the exact size of the file, up to 33554432.",
            ));
        }
    };

    let workspace = common::workspace(&state, &auth, body.workspace_id).await?;
    let artefact_id = looptake_core::uuid_v4(state.entropy.as_ref());
    let key = storage_key(auth.team, workspace.id, artefact_id, filename.as_str())?;

    // The declared length is signed into the URL, so the bucket refuses a body of any other size.
    let options = looptake_storage::PutOptions::for_key(&key).with_declared_size(bytes);
    let signed = state
        .storage
        .presigned_put(&key, upload_ttl(), &options)
        .await?;

    Ok(created(serde_json::json!({
        "artefactId": artefact_id,
        "filename": filename.as_str(),
        "kind": kind.as_str(),
        "bytes": bytes,
        "uploadUrl": signed.url().as_str(),
        "contentType": options.content_type(),
        "expiresAt": view::stamp(signed.expires_at()),
    })))
}

/// `POST /influencers/{id}/consent` — 200, record an attestation, a withdrawal or a refusal.
///
/// `attest` requires an artefact. `withdraw` and `refuse` permit one but never require it, so a
/// withdrawal is never blocked by paperwork; a supplied document is verified and stored like a
/// release. A missing upload is refused before any row is written, with a message that says
/// omitting the field works (see [`missing_upload_for`]).
pub async fn record(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::InfluencersWrite>,
    Id(id): Id<InfluencerId>,
    headers: HeaderMap,
    Body(body): Body<RecordConsent>,
) -> Result<Response, ApiError> {
    // Read through the tenant scope first: another team's likeness is a not-found before anything
    // is validated.
    let influencer = state.store.influencer(auth.team, id).await?;
    let (new, audit, action) = decision(
        &state,
        &auth,
        influencer.workspace_id,
        ConsentTarget::Influencer(id),
        &body,
        &headers,
    )
    .await?;
    let written = state.store.record_consent(auth.team, new, audit).await?;

    Ok(ok(serde_json::json!({
        "influencerId": id,
        "consentStatus": action.resulting_status().as_str(),
        "consentPermitsRender": action.resulting_status().permits_new_render(),
        "record": view::consent_record(&written),
        // A withdrawal does not cancel runs already launched; cancelling a customer's calendar is
        // their decision. So the response lists them, and each can be stopped with
        // `POST /automations/{id}/cancel`.
        "runningAutomations": running_automations(&state, &auth, &influencer).await,
    })))
}

/// Check a consent decision about an existing likeness and build its record and audit entry.
/// Shared by influencers and character elements.
///
/// # Errors
///
/// [`ApiError::Invalid`] for a bad action, statement or missing artefact; [`ApiError::NotFound`]
/// when the artefact it names was never uploaded.
pub async fn decision(
    state: &AppState,
    auth: &Auth,
    workspace: WorkspaceId,
    target: ConsentTarget,
    body: &RecordConsent,
    headers: &HeaderMap,
) -> Result<
    (
        looptake_db::influencers::consent::NewConsentRecord,
        looptake_db::audit::NewAuditEntry,
        ConsentAction,
    ),
    ApiError,
> {
    let action = ConsentAction::parse(body.action.as_deref().unwrap_or_default())
        .map_err(|_| ApiError::Invalid("`action` must be `attest`, `withdraw` or `refuse`."))?;
    let statement = common::required_text(
        body.statement.as_deref(),
        MAX_STATEMENT,
        "`statement` is required: say what is being attested, withdrawn or refused.",
        "`statement` is too long.",
    )?;
    let subject_name = subject_name(body.subject_name.as_deref())?;

    let artefact = match (action.requires_artefact(), body.artefact.as_ref()) {
        (_, Some(reference)) => Some(
            verify(
                state,
                auth.team,
                workspace,
                reference,
                missing_upload_for(action),
            )
            .await?,
        ),
        (true, None) => {
            return Err(ApiError::Invalid(
                "`artefact` is required to attest: upload the release or recorded statement to \
                 POST /influencers/consent-artefacts first.",
            ));
        }
        // A withdrawal or a refusal never needs a document: the stricter direction must not be the
        // harder one to take.
        (false, None) => None,
    };

    let (actor_type, actor_id, actor_label) = common::actor(state, auth).await;
    let (ip, user_agent) = origin(headers);

    let new = looptake_db::influencers::consent::NewConsentRecord {
        id: looptake_core::uuid_v4(state.entropy.as_ref()),
        workspace_id: workspace,
        target,
        action,
        // All three actions are about a real person. A synthetic character has no consent to
        // record; see `InfluencerReservation::consent`.
        subject_kind: SubjectKind::RealPerson,
        subject_name,
        statement: statement.clone(),
        artefact_key: artefact.as_ref().map(|found| found.key.clone()),
        artefact_kind: artefact.as_ref().map(|found| found.kind),
        artefact_bytes: artefact.as_ref().map(|found| found.bytes),
        artefact_sha256: artefact.as_ref().map(|found| found.sha256.clone()),
        actor_type,
        actor_id,
        actor_label: actor_label.clone(),
        ip_address: ip.clone(),
        user_agent: user_agent.clone(),
    };

    let (audit_action, target_type, target_id) = match target {
        ConsentTarget::Influencer(id) => (action.audit_action(), "influencer", id.as_uuid()),
        ConsentTarget::Element(id) => (action.element_audit_action(), "element", id.as_uuid()),
    };
    let audit = looptake_db::audit::NewAuditEntry {
        id: looptake_core::uuid_v4(state.entropy.as_ref()),
        workspace_id: Some(workspace),
        actor_type,
        actor_id,
        actor_label,
        action: audit_action.to_owned(),
        target_type: Some(target_type.to_owned()),
        target_id: Some(target_id),
        metadata: audit_metadata(&statement, artefact.as_ref()),
        ip_address: ip,
        user_agent,
    };
    Ok((new, audit, action))
}

/// The launched runs that will keep using this likeness until somebody cancels them.
///
/// Best effort: the withdrawal is already recorded, so an error here must not fail the request
/// (a retry would write a second withdrawal).
async fn running_automations(
    state: &AppState,
    auth: &Auth,
    influencer: &looptake_db::influencers::Influencer,
) -> serde_json::Value {
    use looptake_core::AutomationStatus::{Generating, Launched, Review};

    let Ok(page) = state
        .store
        .automations(
            auth.team,
            influencer.workspace_id,
            looptake_db::Page::new(Some(1), Some(looptake_db::MAX_PAGE_SIZE)),
        )
        .await
    else {
        tracing::warn!(
            influencer = %influencer.id,
            "could not list the runs still using this likeness; the consent record stands"
        );
        return serde_json::Value::Array(Vec::new());
    };

    serde_json::json!(
        page.items
            .iter()
            .filter(|row| row.influencer_id == Some(influencer.id)
                && matches!(row.status, Generating | Review | Launched))
            .map(|row| serde_json::json!({
                "id": row.id,
                "name": row.name,
                "status": row.status.as_str(),
            }))
            .collect::<Vec<_>>()
    )
}

/// Build the attestation a `POST /influencers` body carries, or refuse the create.
///
/// A synthetic character needs nothing; a real person needs a statement and a verified artefact.
/// A request that says neither is treated as a real person and refused.
///
/// # Errors
///
/// [`ApiError::Invalid`] when the attestation is missing or incomplete; [`ApiError::NotFound`]
/// when the artefact it names was never uploaded.
pub async fn for_create(
    state: &AppState,
    auth: &Auth,
    workspace: WorkspaceId,
    target: ConsentTarget,
    subject: SubjectKind,
    attestation: Option<&Attestation>,
    headers: &HeaderMap,
) -> Result<
    (
        Option<looptake_db::influencers::consent::NewConsentRecord>,
        looptake_db::audit::NewAuditEntry,
    ),
    ApiError,
> {
    let (actor_type, actor_id, actor_label) = common::actor(state, auth).await;
    let (ip, user_agent) = origin(headers);
    let (created_action, target_type, target_id) = match target {
        ConsentTarget::Influencer(id) => (
            looptake_core::INFLUENCER_CREATED_ACTION,
            "influencer",
            id.as_uuid(),
        ),
        ConsentTarget::Element(id) => (
            looptake_core::consent::ELEMENT_CREATED_ACTION,
            "element",
            id.as_uuid(),
        ),
    };

    let mut metadata = serde_json::json!({ "subject": subject.as_str() });
    let consent = if subject.requires_artefact() {
        let attestation = attestation.ok_or(ApiError::Invalid(
            "`consent` is required when `subject` is `real_person`, and `subject` defaults to \
             `real_person` when it is not given. Send `subject: \"synthetic\"` for a wholly \
             invented character, or attest to holding the subject's release and attach it.",
        ))?;
        let statement = common::required_text(
            attestation.statement.as_deref(),
            MAX_STATEMENT,
            "`consent.statement` is required: say what the subject agreed to.",
            "`consent.statement` is too long.",
        )?;
        let reference = attestation.artefact.as_ref().ok_or(ApiError::Invalid(
            "`consent.artefact` is required: upload the release or recorded statement to \
             POST /influencers/consent-artefacts first.",
        ))?;
        let found = verify(
            state,
            auth.team,
            workspace,
            reference,
            missing_upload_for(ConsentAction::Attest),
        )
        .await?;
        metadata = audit_metadata(&statement, Some(&found));
        metadata_insert(&mut metadata, "subject", subject.as_str().into());

        Some(looptake_db::influencers::consent::NewConsentRecord {
            id: looptake_core::uuid_v4(state.entropy.as_ref()),
            workspace_id: workspace,
            target,
            action: ConsentAction::Attest,
            subject_kind: subject,
            subject_name: subject_name(attestation.subject_name.as_deref())?,
            statement,
            artefact_key: Some(found.key.clone()),
            artefact_kind: Some(found.kind),
            artefact_bytes: Some(found.bytes),
            artefact_sha256: Some(found.sha256.clone()),
            actor_type,
            actor_id,
            actor_label: actor_label.clone(),
            ip_address: ip.clone(),
            user_agent: user_agent.clone(),
        })
    } else {
        // A synthetic character has no consent, but the claim that it is synthetic is recorded in
        // the append-only table, so it is clear who made it.
        if attestation.is_some_and(|value| value.artefact.is_some()) {
            return Err(ApiError::Invalid(
                "`consent.artefact` cannot be attached to a `synthetic` subject: a wholly \
                 invented character has nobody to hold a release from.",
            ));
        }
        None
    };

    Ok((
        consent,
        looptake_db::audit::NewAuditEntry {
            id: looptake_core::uuid_v4(state.entropy.as_ref()),
            workspace_id: Some(workspace),
            actor_type,
            actor_id,
            actor_label,
            action: created_action.to_owned(),
            target_type: Some(target_type.to_owned()),
            target_id: Some(target_id),
            metadata,
            ip_address: ip,
            user_agent,
        },
    ))
}

/// What to say when the artefact names an upload that never arrived.
///
/// On `attest` the only fix is to complete the upload. On `withdraw` or `refuse` the message also
/// says the field can be dropped, so a customer never concludes they cannot stop.
const fn missing_upload_for(action: ConsentAction) -> &'static str {
    if action.requires_artefact() {
        "`artefact` names an upload that never arrived in this workspace. PUT the file to the \
         `uploadUrl` returned by POST /influencers/consent-artefacts, then attest."
    } else {
        "`artefact` names an upload that never arrived in this workspace. It is optional here: \
         send this request again without `artefact` to record the decision immediately, or PUT \
         the file to the `uploadUrl` returned by POST /influencers/consent-artefacts first."
    }
}

/// Prove an artefact exists, measure it and digest it.
///
/// `head` first, so an oversized upload is never read. The size recorded is the bucket's, never
/// the caller's. `missing` is the refusal to use; see [`missing_upload_for`].
///
/// # Errors
///
/// [`ApiError::NotFound`] when nothing was uploaded to the id.
async fn verify(
    state: &AppState,
    team: looptake_core::TeamId,
    workspace: WorkspaceId,
    reference: &ArtefactRef,
    missing: &'static str,
) -> Result<VerifiedArtefact, ApiError> {
    let kind =
        ArtefactKind::parse(reference.kind.as_deref().unwrap_or_default()).map_err(|_| {
            ApiError::Invalid("`artefact.kind` must be `written_release` or `recorded_statement`.")
        })?;
    let filename = filename_for(kind, reference.filename.as_deref())?;
    let id = reference
        .id
        .ok_or(ApiError::Invalid("`artefact.id` is required."))?;

    // Rebuilt from the caller's team and the likeness's workspace, never parsed from a
    // client-supplied path, so the team segment cannot be edited.
    let key = storage_key(team, workspace, id, filename.as_str())?;

    let meta = state
        .storage
        .head(&key)
        .await
        .map_err(|error| match error {
            looptake_storage::StorageError::NotFound { .. } => ApiError::Invalid(missing),
            other => other.into(),
        })?;
    if meta.size == 0 {
        return Err(ApiError::Invalid(
            "`artefact` names an empty object. A release with no bytes in it is not a release.",
        ));
    }
    if meta.size > MAX_ARTEFACT_BYTES {
        return Err(ApiError::Invalid(
            "`artefact` is larger than this endpoint will record.",
        ));
    }

    let body = state.storage.get(&key).await?;
    let digest = sha2::Sha256::digest(&body);

    Ok(VerifiedArtefact {
        key: key.to_path(),
        kind,
        // The bucket's measurement, not the caller's declaration. Cannot overflow under the cap;
        // no unwrap outside tests.
        bytes: i64::try_from(meta.size).unwrap_or(i64::MAX),
        sha256: hex(&digest),
    })
}

/// The key an artefact lives under.
///
/// `ObjectKind::ConsentArtefact` maps to `RetentionClass::Invoice`, which never expires and which
/// `looptake_storage` refuses to delete, so the release outlives the likeness.
fn storage_key(
    team: looptake_core::TeamId,
    workspace: WorkspaceId,
    artefact_id: uuid::Uuid,
    filename: &str,
) -> Result<looptake_storage::StorageKey, ApiError> {
    looptake_storage::StorageKey::new(
        team,
        workspace,
        looptake_storage::ObjectKind::ConsentArtefact,
        artefact_id,
        filename,
    )
    .map_err(|error| {
        tracing::debug!(error = %error, "rejected a consent artefact filename");
        ApiError::Invalid(
            "`filename` must be a plain name with an extension, using letters, digits, `.`, `_` \
             and `-` only.",
        )
    })
}

/// Validate a filename against the storage crate's rules *and* against what this kind of evidence
/// can be.
///
/// [`ArtefactKind::permitted_extensions`] keeps the undeletable prefix from becoming free
/// permanent storage for any file.
fn filename_for(
    kind: ArtefactKind,
    value: Option<&str>,
) -> Result<looptake_storage::FileName, ApiError> {
    let raw = value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or(ApiError::Invalid(
            "`filename` is required, including its extension.",
        ))?;
    let filename = looptake_storage::FileName::new(raw).map_err(|error| {
        tracing::debug!(error = %error, "rejected a consent artefact filename");
        ApiError::Invalid(
            "`filename` must be a plain name with an extension, using letters, digits, `.`, `_` \
             and `-` only.",
        )
    })?;
    if !kind.permits_extension(filename.extension()) {
        return Err(match kind {
            ArtefactKind::WrittenRelease => {
                ApiError::Invalid("a `written_release` must be a pdf, png, jpg, jpeg or webp file.")
            }
            ArtefactKind::RecordedStatement => ApiError::Invalid(
                "a `recorded_statement` must be an mp4, webm, mov, m4a, mp3 or wav file.",
            ),
        });
    }
    Ok(filename)
}

fn subject_name(value: Option<&str>) -> Result<Option<String>, ApiError> {
    let Some(raw) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    if raw.chars().count() > MAX_SUBJECT_NAME {
        return Err(ApiError::Invalid("`subjectName` is too long."));
    }
    Ok(Some(raw.to_owned()))
}

/// What the audit entry carries beside the action.
///
/// The artefact's key and digest are duplicated here because deleting an influencer cascades its
/// consent rows away, and `audit_log` cannot be deleted by the application.
fn audit_metadata(statement: &str, artefact: Option<&VerifiedArtefact>) -> serde_json::Value {
    let mut value = serde_json::json!({ "statement": statement });
    if let Some(found) = artefact {
        metadata_insert(&mut value, "artefactKey", found.key.clone().into());
        metadata_insert(&mut value, "artefactKind", found.kind.as_str().into());
        metadata_insert(&mut value, "artefactBytes", found.bytes.into());
        metadata_insert(&mut value, "artefactSha256", found.sha256.clone().into());
    }
    value
}

/// Add a field to an audit metadata object.
///
/// A no-op on a non-object, not a panic: the consent record is already decided.
fn metadata_insert(target: &mut serde_json::Value, field: &str, value: serde_json::Value) {
    if let Some(object) = target.as_object_mut() {
        object.insert(field.to_owned(), value);
    }
}

/// The request's origin, for the consent record and the audit entry.
///
/// Forgeable without a proxy (see `ClientIp`), so it is evidence beside the actor id, never an
/// authorisation decision.
pub(super) fn origin(headers: &HeaderMap) -> (Option<String>, Option<String>) {
    let ip = headers
        .get("x-forwarded-for")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(',').next())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let user_agent = headers
        .get(axum::http::header::USER_AGENT)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        // Bounded: a `User-Agent` is chosen by the caller and this becomes a column.
        .map(|value| value.chars().take(300).collect());
    (ip, user_agent)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Harness;

    #[test]
    fn a_body_that_says_nothing_about_the_subject_is_treated_as_a_real_person() {
        // The default must stay `RealPerson`; otherwise callers who omit the field skip consent.
        assert_eq!(subject(None).expect("defaults"), SubjectKind::RealPerson);
        assert_eq!(
            subject(Some("  ")).expect("defaults"),
            SubjectKind::RealPerson
        );
        assert_eq!(
            subject(Some("synthetic")).expect("parses"),
            SubjectKind::Synthetic
        );
    }

    #[test]
    fn a_misspelled_subject_is_refused_rather_than_guessed_at() {
        // A guess could fall on the permissive branch, which skips consent.
        for hostile in ["realperson", "real person", "Synthetic", "person", "true"] {
            assert!(subject(Some(hostile)).is_err(), "{hostile} was accepted");
        }
    }

    #[test]
    fn an_artefact_filename_has_to_be_something_that_document_could_be() {
        assert!(filename_for(ArtefactKind::WrittenRelease, Some("release.pdf")).is_ok());
        assert!(filename_for(ArtefactKind::RecordedStatement, Some("statement.mp4")).is_ok());

        // The storage crate's own refusals still apply: traversal, leading slash, active content,
        // no extension.
        for hostile in [
            "../../invoice.pdf",
            "/etc/passwd.pdf",
            "release.html",
            "release",
            "",
            "a\0.pdf",
        ] {
            assert!(
                filename_for(ArtefactKind::WrittenRelease, Some(hostile)).is_err(),
                "{hostile:?} was accepted"
            );
        }
        // ...and this module's own: the undeletable prefix must not store arbitrary files.
        assert!(filename_for(ArtefactKind::WrittenRelease, Some("release.zip")).is_err());
        assert!(filename_for(ArtefactKind::WrittenRelease, Some("release.mp4")).is_err());
        assert!(filename_for(ArtefactKind::RecordedStatement, Some("release.pdf")).is_err());
    }

    #[tokio::test]
    async fn an_upload_url_writes_into_the_prefix_that_never_expires() {
        // Under `media/` an artefact would be deletable and get a public CDN URL. Checked on the
        // URL the customer is given.
        let harness = Harness::new().await;
        let response = harness
            .post(
                "/api/v1/influencers/consent-artefacts",
                serde_json::json!({
                    "kind": "written_release",
                    "filename": "release.pdf",
                    "bytes": 4,
                }),
            )
            .await;
        assert_eq!(response.status, 201);

        let url = response.data()["uploadUrl"]
            .as_str()
            .expect("an upload url")
            .to_owned();
        assert!(url.contains("/invoice/"), "{url}");
        assert!(!url.contains("/media/"), "{url}");
        assert!(url.contains("/consent/"), "{url}");
    }

    #[tokio::test]
    async fn an_upload_url_is_bounded_by_the_length_it_signed() {
        // Without the signed length a presigned PUT has no size bound. The fake honours the
        // signature as a bucket does.
        let harness = Harness::new().await;
        let response = harness
            .post(
                "/api/v1/influencers/consent-artefacts",
                serde_json::json!({
                    "kind": "written_release",
                    "filename": "release.pdf",
                    "bytes": 4,
                }),
            )
            .await;
        let url: url::Url = response.data()["uploadUrl"]
            .as_str()
            .expect("an upload url")
            .parse()
            .expect("a url");

        let refused = harness
            .storage
            .upload_to_presigned(&url, bytes::Bytes::from_static(b"much longer than four"));
        assert!(refused.is_err(), "the bucket accepted the wrong length");
        assert!(
            harness
                .storage
                .upload_to_presigned(&url, bytes::Bytes::from_static(b"%PDF"))
                .is_ok()
        );
    }

    /// Mint an upload URL, complete the upload through it, and hand back the reference an
    /// attestation names.
    ///
    /// Goes through the URL, not `put`, so the signed length is exercised.
    async fn lodge(harness: &Harness, body: &[u8]) -> serde_json::Value {
        let minted = harness
            .post(
                "/api/v1/influencers/consent-artefacts",
                serde_json::json!({
                    "kind": "written_release",
                    "filename": "release.pdf",
                    "bytes": body.len(),
                }),
            )
            .await;
        assert_eq!(minted.status, 201, "{:?}", minted.body());
        let url: url::Url = minted.data()["uploadUrl"]
            .as_str()
            .expect("an upload url")
            .parse()
            .expect("a url");
        harness
            .storage
            .upload_to_presigned(&url, bytes::Bytes::copy_from_slice(body))
            .expect("the upload");

        serde_json::json!({
            "id": minted.data()["artefactId"],
            "filename": "release.pdf",
            "kind": "written_release",
        })
    }

    #[tokio::test]
    async fn a_real_person_is_created_with_the_release_on_the_record() {
        let harness = Harness::new().await;
        let artefact = lodge(&harness, b"%PDF-1.7 a signed likeness release").await;

        let response = harness
            .post(
                "/api/v1/influencers",
                serde_json::json!({
                    "name": "Mara",
                    "imageUrl": "https://cdn.example.com/mara.jpg",
                    "subject": "real_person",
                    "consent": {
                        "subjectName": "Mara Okonkwo",
                        "statement": "Signed likeness release, worldwide, 12 months, on file.",
                        "artefact": artefact,
                    },
                }),
            )
            .await;
        assert_eq!(response.status, 201, "{:?}", response.body());
        assert_eq!(
            response.data()["consentStatus"],
            serde_json::json!("attested")
        );

        // The record, with the artefact measured by the bucket rather than declared by the caller.
        let records = harness.store.consent_rows();
        let record = records.last().expect("a consent record");
        assert_eq!(record.action, ConsentAction::Attest);
        assert_eq!(record.subject_kind, SubjectKind::RealPerson);
        assert_eq!(record.subject_name.as_deref(), Some("Mara Okonkwo"));
        assert_eq!(record.artefact_bytes, Some(34));
        assert_eq!(
            record.artefact_sha256.as_deref().map(str::len),
            Some(64),
            "the digest is what makes the lodged document identifiable later"
        );
        // Under the prefix that never expires and cannot be deleted.
        let key = record.artefact_key.as_deref().expect("an artefact key");
        assert!(key.starts_with("invoice/"), "{key}");
        let parsed = looptake_storage::StorageKey::parse(key).expect("a valid key");
        assert_eq!(parsed.kind(), looptake_storage::ObjectKind::ConsentArtefact);
        assert!(!parsed.retention().permits_delete());

        // ...and who said it.
        assert_eq!(record.actor_type, looptake_db::ActorType::ApiKey);
        assert!(record.actor_id.is_some());

        // The audit entry also carries the key and digest; it outlives the consent row.
        let audit = harness.store.audit_rows();
        let entry = audit
            .iter()
            .find(|entry| entry.action == looptake_core::INFLUENCER_CREATED_ACTION)
            .expect("an audit entry for the create");
        assert_eq!(entry.target_type.as_deref(), Some("influencer"));
        assert_eq!(
            entry.metadata["artefactSha256"].as_str(),
            record.artefact_sha256.as_deref()
        );
        assert_eq!(entry.metadata["subject"], serde_json::json!("real_person"));
    }

    #[tokio::test]
    async fn an_attestation_naming_an_upload_that_never_happened_creates_nothing() {
        // A well-formed id and filename with no upload: `head` misses and the create is refused
        // before any usage is held.
        let harness = Harness::new().await;
        let before = harness.store.usage_rows().len();
        let response = harness
            .post(
                "/api/v1/influencers",
                serde_json::json!({
                    "name": "Mara",
                    "imageUrl": "https://cdn.example.com/mara.jpg",
                    "subject": "real_person",
                    "consent": {
                        "statement": "I hold a release.",
                        "artefact": {
                            "id": uuid::Uuid::from_u128(9_999),
                            "filename": "release.pdf",
                            "kind": "written_release",
                        },
                    },
                }),
            )
            .await;
        assert_eq!(response.status, 400);
        assert_eq!(harness.store.usage_rows().len(), before);
        assert!(
            harness.store.consent_rows().is_empty(),
            "an unverified attestation reached the record"
        );
    }

    #[tokio::test]
    async fn a_real_person_without_any_attestation_is_refused() {
        let harness = Harness::new().await;
        let response = harness
            .post(
                "/api/v1/influencers",
                serde_json::json!({
                    "name": "Mara",
                    "imageUrl": "https://cdn.example.com/mara.jpg",
                    "subject": "real_person",
                }),
            )
            .await;
        assert_eq!(response.status, 400);
        assert!(harness.store.consent_rows().is_empty());
    }

    #[tokio::test]
    async fn a_synthetic_character_records_no_consent_and_still_names_who_claimed_it() {
        // A synthetic claim is still recorded in the audit log.
        let harness = Harness::new().await;
        let response = harness
            .post(
                "/api/v1/influencers",
                serde_json::json!({
                    "name": "Nobody",
                    "imageUrl": "https://cdn.example.com/nobody.jpg",
                    "subject": "synthetic",
                }),
            )
            .await;
        assert_eq!(response.status, 201);
        assert!(harness.store.consent_rows().is_empty());

        let audit = harness.store.audit_rows();
        let entry = audit.last().expect("an audit entry");
        assert_eq!(entry.action, looptake_core::INFLUENCER_CREATED_ACTION);
        assert_eq!(entry.metadata["subject"], serde_json::json!("synthetic"));
        assert_eq!(entry.actor_type, looptake_db::ActorType::ApiKey);
    }

    #[tokio::test]
    async fn a_synthetic_character_cannot_be_given_somebody_elses_release() {
        // Claiming `synthetic` while attaching an artefact is refused.
        let harness = Harness::new().await;
        let artefact = lodge(&harness, b"%PDF-1.7 release").await;
        let response = harness
            .post(
                "/api/v1/influencers",
                serde_json::json!({
                    "name": "Nobody",
                    "imageUrl": "https://cdn.example.com/nobody.jpg",
                    "subject": "synthetic",
                    "consent": { "statement": "x", "artefact": artefact },
                }),
            )
            .await;
        assert_eq!(response.status, 400);
    }

    #[tokio::test]
    async fn withdrawing_stops_new_renders_and_leaves_published_media_alone() {
        // The rejection path, end to end.
        let harness = Harness::new().await;
        let path = format!("/api/v1/influencers/{}/consent", harness.influencer);

        // Renders while consent is in force.
        let before = harness
            .post(
                &format!("/api/v1/influencers/{}/videos", harness.influencer),
                serde_json::json!({ "script": "A stockout costs the customer.", "duration": 5 }),
            )
            .await;
        assert_eq!(before.status, 202);

        let withdrawal = harness
            .post(
                &path,
                serde_json::json!({
                    "action": "withdraw",
                    "statement": "The subject withdrew their consent by email on 12 August.",
                }),
            )
            .await;
        assert_eq!(withdrawal.status, 200, "{:?}", withdrawal.body());
        assert_eq!(
            withdrawal.data()["consentPermitsRender"],
            serde_json::json!(false)
        );
        // The response names what a withdrawal does not stop.
        assert!(withdrawal.data()["runningAutomations"].is_array());

        // The audit entry targets the influencer's id, so it survives the influencer row.
        let audit = harness.store.audit_rows();
        let entry = audit
            .iter()
            .find(|entry| entry.action == "influencer.consent.withdrawn")
            .expect("a withdrawal is an audited act");
        assert_eq!(entry.target_type.as_deref(), Some("influencer"));
        assert_eq!(entry.target_id, Some(harness.influencer.as_uuid()));
        assert_eq!(
            entry.metadata["statement"],
            serde_json::json!("The subject withdrew their consent by email on 12 August.")
        );
        // This withdrawal carried no document. See
        // `a_document_lodged_with_a_withdrawal_is_recorded_rather_than_discarded`.
        assert!(entry.metadata["artefactKey"].is_null());

        // No new render: 409, not 403, because a fresh attestation can change the state back.
        let after = harness
            .post(
                &format!("/api/v1/influencers/{}/videos", harness.influencer),
                serde_json::json!({ "script": "One more read.", "duration": 5 }),
            )
            .await;
        assert_eq!(after.status, 409);
        assert_eq!(after.error_type().as_deref(), Some("conflict"));

        // The live post is untouched and still names the influencer.
        let post = harness
            .get(&format!("/api/v1/posts/{}", harness.post))
            .await;
        assert_eq!(post.status, 200);
    }

    #[tokio::test]
    async fn a_withdrawal_names_the_runs_it_does_not_stop() {
        // A launched run keeps using the likeness until cancelled, and the withdrawal screen lists
        // them from `runningAutomations`, so this checks the field holds the run.
        let harness = Harness::new().await;
        let influencer = harness.influencer.to_string();

        let created = harness
            .post(
                "/api/v1/automations",
                serde_json::json!({
                    "name": "September daily, as the influencer",
                    "ownerType": "influencer",
                    "influencerId": influencer,
                    "cadence": {
                        "postsPerDay": 1,
                        "days": 30,
                        "startDate": "2026-09-01",
                        "times": ["15:00"],
                        "timezone": "Europe/Lisbon",
                    },
                }),
            )
            .await;
        assert_eq!(created.status, 201, "{}", created.body());
        let run = created.data()["id"].as_str().expect("an id").to_owned();

        // A draft does not use the likeness yet; a generating run does.
        let generating = harness
            .post_empty(&format!("/api/v1/automations/{run}/generate"))
            .await;
        assert_eq!(generating.status, 202, "{}", generating.body());

        let withdrawal = harness
            .post(
                &format!("/api/v1/influencers/{influencer}/consent"),
                serde_json::json!({
                    "action": "withdraw",
                    "statement": "The subject asked us to stop using their likeness.",
                }),
            )
            .await;
        assert_eq!(withdrawal.status, 200, "{}", withdrawal.body());

        let runs = withdrawal.data()["runningAutomations"]
            .as_array()
            .cloned()
            .expect("an array");
        // Exactly one: the fixture's own automation is in `review` and belongs to the brand.
        assert_eq!(runs.len(), 1, "{runs:?}");
        assert_eq!(runs[0]["id"], serde_json::json!(run));
        assert_eq!(
            runs[0]["name"],
            serde_json::json!("September daily, as the influencer")
        );
        assert_eq!(runs[0]["status"], serde_json::json!("generating"));
    }

    #[tokio::test]
    async fn a_document_lodged_with_a_withdrawal_is_recorded_rather_than_discarded() {
        // A document named in a withdrawal must be stored, not dropped.
        let harness = Harness::new().await;
        let document: &[u8] = b"%PDF-1.7 the subject's revocation letter";
        let artefact = lodge(&harness, document).await;

        let withdrawal = harness
            .post(
                &format!("/api/v1/influencers/{}/consent", harness.influencer),
                serde_json::json!({
                    "action": "withdraw",
                    "statement": "The subject withdrew by letter; the letter is attached.",
                    "artefact": artefact,
                }),
            )
            .await;
        assert_eq!(withdrawal.status, 200, "{:?}", withdrawal.body());
        assert_eq!(
            withdrawal.data()["consentPermitsRender"],
            serde_json::json!(false),
            "attaching a document must not change what a withdrawal does"
        );

        let records = harness.store.consent_rows();
        let record = records.last().expect("a consent record");
        assert_eq!(record.action, ConsentAction::Withdraw);
        // The bucket's measurement, not the caller's declaration.
        assert_eq!(
            record.artefact_bytes,
            Some(i64::try_from(document.len()).expect("a test document fits in an i64"))
        );
        assert_eq!(record.artefact_kind, Some(ArtefactKind::WrittenRelease));
        assert_eq!(
            record.artefact_sha256.as_deref().map(str::len),
            Some(64),
            "a document with no digest is not identifiable later, which is the whole point"
        );
        // Under the undeletable prefix, like an attestation's release.
        let key = record.artefact_key.as_deref().expect("an artefact key");
        let parsed = looptake_storage::StorageKey::parse(key).expect("a valid key");
        assert_eq!(parsed.kind(), looptake_storage::ObjectKind::ConsentArtefact);
        assert!(!parsed.retention().permits_delete());

        // ...and the audit entry carries it too.
        let audit = harness.store.audit_rows();
        let entry = audit
            .iter()
            .find(|entry| entry.action == "influencer.consent.withdrawn")
            .expect("a withdrawal is an audited act");
        assert_eq!(
            entry.metadata["artefactSha256"].as_str(),
            record.artefact_sha256.as_deref()
        );
    }

    #[tokio::test]
    async fn paperwork_can_never_block_a_withdrawal() {
        // A document that did not arrive is refused, not half-recorded, and the refusal names the
        // way out.
        let harness = Harness::new().await;
        let refused = harness
            .post(
                &format!("/api/v1/influencers/{}/consent", harness.influencer),
                serde_json::json!({
                    "action": "withdraw",
                    "statement": "The subject withdrew by letter.",
                    "artefact": {
                        "id": uuid::Uuid::from_u128(4_242),
                        "filename": "revocation.pdf",
                        "kind": "written_release",
                    },
                }),
            )
            .await;
        assert_eq!(refused.status, 400);
        assert!(
            harness.store.consent_rows().is_empty(),
            "a refused artefact must not leave a withdrawal half-recorded"
        );
        let message = refused.body()["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        assert!(
            message.contains("without `artefact`"),
            "the refusal has to name the way out: {message}"
        );

        // ...and the way out works at once, with no upload.
        let withdrawal = harness
            .post(
                &format!("/api/v1/influencers/{}/consent", harness.influencer),
                serde_json::json!({
                    "action": "withdraw",
                    "statement": "The subject withdrew by letter.",
                }),
            )
            .await;
        assert_eq!(withdrawal.status, 200, "{:?}", withdrawal.body());
        assert_eq!(
            withdrawal.data()["consentPermitsRender"],
            serde_json::json!(false)
        );
    }

    #[tokio::test]
    async fn every_paid_path_that_uses_a_likeness_is_behind_the_same_gate() {
        // Five call sites, one rule.
        let harness = Harness::new().await;
        let refusal = harness
            .post(
                &format!("/api/v1/influencers/{}/consent", harness.influencer),
                serde_json::json!({
                    "action": "refuse",
                    "statement": "The subject refused when asked.",
                }),
            )
            .await;
        assert_eq!(refusal.status, 200);

        let influencer = harness.influencer.to_string();
        for (path, body) in [
            (
                format!("/api/v1/influencers/{influencer}/videos"),
                serde_json::json!({ "script": "x", "duration": 5 }),
            ),
            (
                "/api/v1/content/talking-head".to_owned(),
                serde_json::json!({ "script": "x", "influencerId": influencer }),
            ),
            (
                "/api/v1/posts".to_owned(),
                serde_json::json!({
                    "videoUrl": "https://cdn.example.com/clip.mp4",
                    "ownerType": "influencer",
                    "influencerId": influencer,
                    "selectedAccounts": { "vicevox": [harness.tiktok_account.to_string()] },
                }),
            ),
            (
                "/api/v1/automations".to_owned(),
                serde_json::json!({
                    "name": "Daily",
                    "ownerType": "influencer",
                    "influencerId": influencer,
                }),
            ),
        ] {
            let response = harness.post(&path, body).await;
            assert_eq!(
                response.status, 409,
                "{path} let a refused likeness through"
            );
        }
    }

    #[tokio::test]
    async fn consent_can_be_given_again_and_the_history_keeps_both() {
        // A withdrawn subject can consent again; the earlier records must remain.
        let harness = Harness::new().await;
        let path = format!("/api/v1/influencers/{}/consent", harness.influencer);

        harness
            .post(
                &path,
                serde_json::json!({ "action": "withdraw", "statement": "Withdrawn by email." }),
            )
            .await;

        let artefact = lodge(&harness, b"%PDF-1.7 a second, later release").await;
        let again = harness
            .post(
                &path,
                serde_json::json!({
                    "action": "attest",
                    "subjectName": "Mara Okonkwo",
                    "statement": "Re-signed on 13 August for a further 12 months.",
                    "artefact": artefact,
                }),
            )
            .await;
        assert_eq!(again.status, 200, "{:?}", again.body());
        assert_eq!(
            again.data()["consentPermitsRender"],
            serde_json::json!(true)
        );

        let detail = harness
            .get(&format!("/api/v1/influencers/{}", harness.influencer))
            .await;
        let records = detail.data()["consentRecords"]
            .as_array()
            .expect("the history")
            .clone();
        assert_eq!(records.len(), 2, "the withdrawal was lost");
        // Newest first, and both actions still readable.
        assert_eq!(records[0]["action"], serde_json::json!("attest"));
        assert_eq!(records[1]["action"], serde_json::json!("withdraw"));
        // The artefact is published as a key and a digest, never as a URL.
        assert!(records[0]["artefact"]["sha256"].is_string());
        assert!(records[0]["artefact"]["url"].is_null());

        // And the render path agrees again.
        let render = harness
            .post(
                &format!("/api/v1/influencers/{}/videos", harness.influencer),
                serde_json::json!({ "script": "Back on air.", "duration": 5 }),
            )
            .await;
        assert_eq!(render.status, 202);
    }

    #[tokio::test]
    async fn a_withdrawal_needs_no_paperwork_but_does_need_a_reason() {
        // Withdrawing must not require a document.
        let harness = Harness::new().await;
        let path = format!("/api/v1/influencers/{}/consent", harness.influencer);

        let bare = harness
            .post(&path, serde_json::json!({ "action": "withdraw" }))
            .await;
        assert_eq!(bare.status, 400, "a record with no statement is a checkbox");

        let good = harness
            .post(
                &path,
                serde_json::json!({ "action": "withdraw", "statement": "Asked to stop." }),
            )
            .await;
        assert_eq!(good.status, 200);
    }

    #[tokio::test]
    async fn a_likeness_from_before_this_control_still_renders_and_says_it_is_unrecorded() {
        // Rows created before consent existed are `unrecorded` and still render.
        let harness = Harness::new().await;
        harness.store.with_influencer(harness.influencer, |row| {
            row.consent_status = None;
        });

        let detail = harness
            .get(&format!("/api/v1/influencers/{}", harness.influencer))
            .await;
        assert!(detail.data()["consentStatus"].is_null());
        assert_eq!(
            detail.data()["consentPermitsRender"],
            serde_json::json!(true)
        );

        let render = harness
            .post(
                &format!("/api/v1/influencers/{}/videos", harness.influencer),
                serde_json::json!({ "script": "Still working.", "duration": 5 }),
            )
            .await;
        assert_eq!(render.status, 202);
    }

    #[tokio::test]
    async fn another_teams_likeness_cannot_be_attested_for_or_withdrawn() {
        let harness = Harness::new().await;
        let response = harness
            .post(
                &format!("/api/v1/influencers/{}/consent", harness.other_influencer),
                serde_json::json!({ "action": "withdraw", "statement": "Not mine to withdraw." }),
            )
            .await;
        assert_eq!(response.status, 404);
        assert!(harness.store.consent_rows().is_empty());
    }

    #[tokio::test]
    async fn an_artefact_bigger_than_this_endpoint_will_read_is_refused_at_minting() {
        let harness = Harness::new().await;
        for bytes in [0_u64, MAX_ARTEFACT_BYTES + 1] {
            let response = harness
                .post(
                    "/api/v1/influencers/consent-artefacts",
                    serde_json::json!({
                        "kind": "written_release",
                        "filename": "release.pdf",
                        "bytes": bytes,
                    }),
                )
                .await;
            assert_eq!(response.status, 400, "{bytes} bytes was accepted");
        }
    }
}
