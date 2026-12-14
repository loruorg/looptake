//! Settle to zero the usage of work that terminally failed, and record the failure on the row.
//!
//! Usage is reserved before work starts, so the release must run even when no consumer code did
//! (a killed worker's job is buried by the reclaimer). [`crate::runtime`] queues this job from the
//! failing job's `release` block. Settling twice is prevented by the dedupe key, by treating an
//! earlier settlement as success, and authoritatively by a unique ledger index. Work that reserved
//! nothing still has its row marked failed and its orphaned bucket objects swept.

use looptake_core::{ContentId, RenderStatus};
use looptake_db::jobs::Job;
use looptake_storage::{ObjectKind, delete_entity_objects};
use serde::Deserialize;
use uuid::Uuid;

use crate::context::WorkerContext;
use crate::error::{WorkerError, WorkerResult};
use crate::jobs::{payload, team};
use crate::ports::{Settlement, UsageSubject};

/// What a release job is told.
///
/// The same shape as the failing job's `release` block, plus the reason (its `last_error`), so the
/// customer reads why the work failed.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleasePayload {
    /// What the usage is against.
    pub kind: String,
    /// The object's id.
    pub ref_id: Uuid,
    /// Why it failed, for the usage history and for the content row.
    #[serde(default)]
    pub reason: Option<String>,
}

/// Release the usage of one failed piece of work.
///
/// # Errors
///
/// [`WorkerError`]. A ledger that will not answer is retriable; a subject this build does not know
/// is terminal, because retrying will not teach it one.
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    let team = team(job)?;
    let input: ReleasePayload = payload(job)?;

    let Some(subject) = UsageSubject::parse(&input.kind) else {
        return Err(WorkerError::payload(format!(
            "`{}` is not something this worker knows how to release",
            input.kind
        )));
    };

    let reason = input
        .reason
        .clone()
        .unwrap_or_else(|| "this generation failed; its usage was given back".to_owned());

    // Work that reserved nothing (a Turbo render) settles nothing; the row still has to stop
    // saying `rendering`.
    let request = Settlement {
        entry_id: context.uuid(),
        total: 0,
        subject,
        ref_id: input.ref_id,
        note: Some(truncate(&reason)),
    };
    let settled = context.usage.settle(team, &request).await?;

    let marked = mark_failed(context, team, subject, input.ref_id, &reason).await?;
    let removed = match subject {
        UsageSubject::Content => {
            remove_orphaned_objects(context, team, ContentId::from_uuid(input.ref_id)).await?
        }
        // No other subject owns an object: influencer media are provider URLs we never wrote, and a
        // studio refund reaches its content row through `UsageSubject::Content`.
        // A Lab item's outputs are written only once it succeeds, and a success is never refunded
        // whole.
        UsageSubject::StudioRender
        | UsageSubject::Influencer
        | UsageSubject::InfluencerVideo
        | UsageSubject::Creation
        | UsageSubject::LabItem => 0,
    };

    Ok(serde_json::json!({
        "refId": input.ref_id,
        "kind": subject.as_str(),
        "objectsRemoved": removed,
        "released": settled.released(),
        "alreadySettled": matches!(settled, looptake_db::usage::Settled::AlreadySettled(_)),
        "markedFailed": marked,
    }))
}

/// The kinds this product writes under a content id.
///
/// Not `ObjectKind::ALL`: `ConsentArtefact` and `Invoice` are retained records that storage refuses
/// to delete, and the other kinds are not written under a content id. Checked by
/// [`tests::the_kinds_this_crate_writes_under_a_content_id_are_exactly_the_kinds_it_sweeps`]
/// (this crate only). If it fails, do not just add the kind: decide whether a refunded customer
/// should lose that object (a `Deck` is the editable source and must stay).
const CONTENT_OBJECT_KINDS: [ObjectKind; 4] = [
    ObjectKind::Render,
    ObjectKind::Thumbnail,
    ObjectKind::Asset,
    ObjectKind::Voice,
];

/// Remove the objects a failed piece of work left in the bucket.
///
/// Deletes only when the content row names no object of its own: `failed`, no `storage_key`, no
/// `media`. The columns are read rather than inferred from the status, so an unexpected state keeps
/// the bytes. Keyed on one content row, not a workspace, because many posts may share one render.
/// Unsafe if a render cache ever lets two content rows share one `storage_key`.
///
/// Does not collect: objects of succeeded work, failures that never queued a refund, objects a
/// succeeding retry superseded, or anything under `invoice/`.
///
/// # Errors
///
/// [`WorkerError`]. A bucket error is returned, so the job retries; the refund steps are
/// idempotent.
async fn remove_orphaned_objects(
    context: &WorkerContext,
    team: looptake_core::TeamId,
    id: ContentId,
) -> WorkerResult<usize> {
    let content = match context.content.load(team, id).await {
        Ok(row) => row,
        // The row is gone: no workspace or precondition to read, so do not guess a prefix.
        Err(WorkerError::Missing { .. }) => return Ok(0),
        Err(error) => return Err(error),
    };

    if content.render_status != RenderStatus::Failed
        || content.storage_key.is_some()
        || !content.media.is_empty()
    {
        tracing::debug!(
            content_id = %id,
            status = %content.render_status,
            "leaving the objects of a content row that names one alone"
        );
        return Ok(0);
    }

    let mut removed = 0;
    let mut unfinished = false;
    for kind in CONTENT_OBJECT_KINDS {
        let swept = delete_entity_objects(
            context.objects.as_ref(),
            team,
            content.workspace_id,
            kind,
            id.as_uuid(),
        )
        .await?;
        removed += swept.deleted;
        unfinished |= !swept.is_complete();
    }

    if unfinished {
        // A full listing page: there may be more. Defer so the next attempt takes the next page,
        // rather than report a prefix as cleared when it is not.
        return Err(WorkerError::Deferred {
            reason: format!("{removed} objects removed and the listing was full"),
            retry_in: std::time::Duration::from_secs(1),
        });
    }

    if removed > 0 {
        tracing::info!(
            content_id = %id,
            removed,
            "removed the objects of a refunded content row"
        );
    }
    Ok(removed)
}

/// Record the failure on the object the refund was against.
///
/// The money half (`refunded_at`, `usage_micros = 0`) is written with the ledger entry in one
/// transaction, so it is not repeated here. This moves the status, so a buried job's row does not
/// stay `rendering` or `processing` after the refund. Studio renders are moved via their content
/// row.
async fn mark_failed(
    context: &WorkerContext,
    team: looptake_core::TeamId,
    subject: UsageSubject,
    ref_id: Uuid,
    reason: &str,
) -> WorkerResult<bool> {
    let reason = truncate(reason);
    let outcome = match subject {
        UsageSubject::Content => {
            context
                .content
                .fail_render(team, ContentId::from_uuid(ref_id), &reason)
                .await
        }
        UsageSubject::Influencer => {
            context
                .influencers
                .fail_preview(
                    team,
                    looptake_core::InfluencerId::from_uuid(ref_id),
                    &reason,
                )
                .await
        }
        UsageSubject::InfluencerVideo => {
            context
                .influencers
                .fail_video(team, looptake_core::VideoId::from_uuid(ref_id), &reason)
                .await
        }
        UsageSubject::Creation => context.creations.fail_creation(team, ref_id, &reason).await,
        UsageSubject::LabItem => {
            context
                .lab
                .fail_lab_item(team, ref_id, &reason, context.now())
                .await
        }
        UsageSubject::StudioRender => return Ok(false),
    };
    match outcome {
        Ok(()) => Ok(true),
        // The row is gone or already moved. The money is back; failing would only retry to no
        // effect.
        Err(WorkerError::Missing { .. } | WorkerError::Transition(_)) => Ok(false),
        Err(error) => Err(error),
    }
}

/// The longest failure message that reaches a customer-visible field.
///
/// Provider errors carry upstream text that can be a paragraph; a ledger note and a content row's
/// `last_error` are read in a table cell.
pub const MAX_REASON_CHARS: usize = 300;

/// Cut a failure message to something a table cell can show, on a character boundary.
#[must_use]
pub fn truncate(reason: &str) -> String {
    let trimmed = reason.trim();
    if trimmed.chars().count() <= MAX_REASON_CHARS {
        return trimmed.to_owned();
    }
    let mut out: String = trimmed.chars().take(MAX_REASON_CHARS - 1).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_provider_message_is_cut_on_a_character_boundary() {
        // Byte slicing panics on multi-byte characters; captions are full of emoji.
        let long = "🎬".repeat(500);
        let cut = truncate(&long);
        assert!(cut.chars().count() <= MAX_REASON_CHARS);
        assert!(cut.ends_with('…'));
    }

    #[test]
    fn a_short_message_survives_unchanged() {
        assert_eq!(
            truncate("  the platform refused it  "),
            "the platform refused it"
        );
    }

    #[tokio::test]
    async fn a_release_settles_once_and_stops_the_row_saying_rendering() {
        use looptake_core::{Format, RenderStatus};

        use crate::harness::{Harness, content_id, deck, job, team, workspace};
        use crate::jobs::JobKind;
        use crate::memory::content_row;

        let h = Harness::new();
        let id = content_id(1);
        let mut row = content_row(id, workspace(), Format::TalkingHead, Some(deck()), 10);
        row.render_status = RenderStatus::Rendering;
        h.store.seed_content(team(), row);
        crate::ports::UsageStore::record(
            h.store.as_ref(),
            team(),
            &looptake_db::usage::NewUsage::new(
                uuid::Uuid::from_u128(7),
                looptake_core::UsageKind::StudioRender,
                looptake_core::Lane::Metered,
                10,
                Some(id.as_uuid()),
                "content",
            ),
        )
        .await
        .expect("a reservation");

        let payload = serde_json::json!({
            "kind": "content",
            "refId": id.as_uuid(),
            "reason": "the model declined to produce this content"
        });

        let first = run(
            &h.context,
            &job(JobKind::Release, Some(team()), payload.clone()),
        )
        .await
        .expect("the release runs");
        assert_eq!(first["released"], serde_json::json!(10));
        assert_eq!(first["markedFailed"], serde_json::json!(true));

        let content = h.store.content_row(id).expect("the content row");
        assert_eq!(content.render_status, RenderStatus::Failed);
        assert_eq!(
            content.last_error.as_deref(),
            Some("the model declined to produce this content"),
            "the customer reads why, not just that"
        );

        // A timed-out worker's retry: not an error, and not a second release.
        let second = run(&h.context, &job(JobKind::Release, Some(team()), payload))
            .await
            .expect("the retry is a no-op");
        assert_eq!(second["alreadySettled"], serde_json::json!(true));
        assert_eq!(h.store.settlements().len(), 1, "a job was settled twice");
    }

    #[tokio::test]
    async fn a_turbo_failure_costs_nothing_and_still_marks_the_row() {
        // Turbo formats reserve nothing, but the row still has to stop saying `rendering`.
        use looptake_core::{Format, RenderStatus};

        use crate::harness::{Harness, content_id, deck, job, team, workspace};
        use crate::jobs::JobKind;
        use crate::memory::content_row;

        let h = Harness::new();
        let id = content_id(2);
        let mut row = content_row(id, workspace(), Format::Slideshow, Some(deck()), 0);
        row.render_status = RenderStatus::Rendering;
        h.store.seed_content(team(), row);

        let result = run(
            &h.context,
            &job(
                JobKind::Release,
                Some(team()),
                serde_json::json!({ "kind": "content", "refId": id.as_uuid() }),
            ),
        )
        .await
        .expect("the cleanup runs");

        assert_eq!(result["released"], serde_json::json!(0));
        assert!(
            h.store.settlements().is_empty(),
            "no ledger row for nothing"
        );
        assert_eq!(
            h.store.content_row(id).map(|row| row.render_status),
            Some(RenderStatus::Failed)
        );
    }

    #[tokio::test]
    async fn a_subject_this_build_does_not_know_is_terminal() {
        // Retrying will not teach it one.
        use crate::harness::{Harness, job, team};
        use crate::jobs::JobKind;

        let h = Harness::new();
        let error = run(
            &h.context,
            &job(
                JobKind::Release,
                Some(team()),
                serde_json::json!({
                    "kind": "hologram",
                    "refId": "0192f5a7-c114-4d2e-9b3a-5f6011223344"
                }),
            ),
        )
        .await
        .expect_err("unknown subject");
        assert!(!error.is_retriable(), "{error:?}");
    }

    #[tokio::test]
    async fn a_refunded_preview_stops_saying_it_is_still_rendering() {
        // A buried preview job must not leave the influencer in `processing` after the refund.
        use looptake_core::{InfluencerId, VideoStatus};

        use crate::harness::{Harness, job, team, workspace};
        use crate::jobs::JobKind;
        use crate::ports::InfluencerSubject;

        let h = Harness::new();
        let id = InfluencerId::from_uuid(Uuid::from_u128(0xb001));
        h.store.seed_influencer(
            team(),
            InfluencerSubject {
                id,
                workspace_id: workspace(),
                name: "Mara".to_owned(),
                image_url: "https://cdn.example/mara.jpg".to_owned(),
                description: None,
                gender: None,
                age: None,
                ethnicity: None,
                voice_id: None,
                status: VideoStatus::Processing,
                provider_job_id: None,
            },
        );

        let result = run(
            &h.context,
            &job(
                JobKind::Release,
                Some(team()),
                serde_json::json!({
                    "kind": "influencer",
                    "refId": id.as_uuid(),
                    "reason": "the provider refused the reference image"
                }),
            ),
        )
        .await
        .expect("the refund runs");

        assert_eq!(
            result["released"],
            serde_json::json!(0),
            "nothing was reserved here"
        );
        assert_eq!(result["markedFailed"], serde_json::json!(true));
        let row = h.store.influencer_row(id).expect("the influencer row");
        assert_eq!(row.subject.status, VideoStatus::Failed);
        assert_eq!(
            row.last_error.as_deref(),
            Some("the provider refused the reference image")
        );
    }

    /// Seed a `rendering` content row and put `count` objects of `kind` under an entity id.
    async fn put_object(
        h: &crate::harness::Harness,
        kind: ObjectKind,
        entity: Uuid,
        filename: &str,
    ) -> looptake_storage::StorageKey {
        use crate::harness::{team, workspace};

        let key = looptake_storage::StorageKey::new(team(), workspace(), kind, entity, filename)
            .expect("a key the writers could have built");
        h.context
            .objects
            .put(
                &key,
                bytes::Bytes::from_static(b"encoded"),
                &looptake_storage::PutOptions::for_key(&key),
            )
            .await
            .expect("put");
        key
    }

    /// A refunded render's orphaned objects are removed.
    #[tokio::test]
    async fn a_refunded_render_takes_the_objects_it_left_behind_with_it() {
        use looptake_core::{Format, RenderStatus};

        use crate::harness::{Harness, content_id, deck, job, team, workspace};
        use crate::jobs::JobKind;
        use crate::memory::content_row;

        let h = Harness::new();
        let id = content_id(47);
        let mut row = content_row(id, workspace(), Format::TalkingHead, Some(deck()), 10);
        row.render_status = RenderStatus::Rendering;
        h.store.seed_content(team(), row);

        // A video stored before the render died, plus the kinds the other writers produce under the
        // same id.
        let video = put_object(&h, ObjectKind::Render, id.as_uuid(), "abc.mp4").await;
        let poster = put_object(&h, ObjectKind::Thumbnail, id.as_uuid(), "abc.png").await;
        let ingested = put_object(&h, ObjectKind::Asset, id.as_uuid(), "def.mp4").await;
        let voice = put_object(&h, ObjectKind::Voice, id.as_uuid(), "ghi.m4a").await;

        // A second content row's render. Nothing about this refund is about it.
        let neighbour = content_id(48);
        let untouched = put_object(&h, ObjectKind::Render, neighbour.as_uuid(), "abc.mp4").await;

        let result = run(
            &h.context,
            &job(
                JobKind::Release,
                Some(team()),
                serde_json::json!({
                    "kind": "content",
                    "refId": id.as_uuid(),
                    "reason": "the encoder died"
                }),
            ),
        )
        .await
        .expect("the refund runs");

        assert_eq!(result["objectsRemoved"], serde_json::json!(4));
        for key in [&video, &poster, &ingested, &voice] {
            assert!(
                !h.objects.contains(key),
                "{key} is still in the bucket after the work it belonged to was refunded"
            );
        }
        assert!(
            h.objects.contains(&untouched),
            "another content row's render was taken by a sweep keyed on this one"
        );
        assert_eq!(h.stored().len(), 1);
        assert_eq!(
            h.store.content_row(id).map(|row| row.render_status),
            Some(RenderStatus::Failed)
        );
    }

    /// The other direction, and the one that decides whether this is safe at all.
    #[tokio::test]
    async fn a_row_that_still_names_an_object_keeps_every_object_it_owns() {
        use looptake_core::{Format, RenderStatus};

        use crate::harness::{Harness, content_id, deck, job, team, workspace};
        use crate::jobs::JobKind;
        use crate::memory::content_row;

        let h = Harness::new();
        let id = content_id(49);
        let mut row = content_row(id, workspace(), Format::TalkingHead, Some(deck()), 10);
        // Not reachable by any statement, built directly: a guard that read the status alone would
        // delete this video.
        row.render_status = RenderStatus::Failed;
        let key = put_object(&h, ObjectKind::Render, id.as_uuid(), "abc.mp4").await;
        row.storage_key = Some(key.to_path());
        h.store.seed_content(team(), row);

        let result = run(
            &h.context,
            &job(
                JobKind::Release,
                Some(team()),
                serde_json::json!({ "kind": "content", "refId": id.as_uuid() }),
            ),
        )
        .await
        .expect("the refund runs");

        assert_eq!(result["objectsRemoved"], serde_json::json!(0));
        assert!(
            h.objects.contains(&key),
            "the sweep removed an object the row it was about still points at"
        );
    }

    /// The realistic version of the guard's job: a refund arriving after the render succeeded.
    ///
    /// `mark_failed` cannot move a `ready` row — `Ready` is terminal — so it returns without
    /// changing anything and the sweep meets a row that produced a video the customer has.
    #[tokio::test]
    async fn a_refund_that_arrives_after_the_render_succeeded_leaves_the_video_alone() {
        use looptake_core::{Format, RenderStatus};
        use looptake_db::content::MediaAsset;

        use crate::harness::{Harness, content_id, deck, job, team, workspace};
        use crate::jobs::JobKind;
        use crate::memory::content_row;

        let h = Harness::new();
        let id = content_id(52);
        let mut row = content_row(id, workspace(), Format::TalkingHead, Some(deck()), 10);
        row.render_status = RenderStatus::Ready;
        let key = put_object(&h, ObjectKind::Render, id.as_uuid(), "abc.mp4").await;
        row.storage_key = Some(key.to_path());
        row.media = vec![MediaAsset {
            kind: "video".to_owned(),
            url: "https://cdn.looptake.com/media/abc.mp4".to_owned(),
            width: Some(1080),
            height: Some(1920),
            duration_ms: Some(9_000),
            frame_ms: None,
        }];
        h.store.seed_content(team(), row);

        let result = run(
            &h.context,
            &job(
                JobKind::Release,
                Some(team()),
                serde_json::json!({ "kind": "content", "refId": id.as_uuid() }),
            ),
        )
        .await
        .expect("the refund runs");

        assert_eq!(result["markedFailed"], serde_json::json!(false));
        assert_eq!(result["objectsRemoved"], serde_json::json!(0));
        assert!(
            h.objects.contains(&key),
            "a late refund deleted a video the customer already has"
        );
        assert_eq!(
            h.store.content_row(id).map(|row| row.render_status),
            Some(RenderStatus::Ready)
        );
    }

    /// Only the status clause fails here, so it has its own test. The row is artificial:
    /// `mark_ready` always writes an output with the status.
    #[tokio::test]
    async fn the_status_clause_alone_refuses_a_row_that_is_not_failed() {
        use looptake_core::{Format, RenderStatus};

        use crate::harness::{Harness, content_id, deck, job, team, workspace};
        use crate::jobs::JobKind;
        use crate::memory::content_row;

        let h = Harness::new();
        let id = content_id(53);
        let mut row = content_row(id, workspace(), Format::TalkingHead, Some(deck()), 10);
        row.render_status = RenderStatus::Ready;
        row.storage_key = None;
        row.media = Vec::new();
        h.store.seed_content(team(), row);
        let key = put_object(&h, ObjectKind::Render, id.as_uuid(), "abc.mp4").await;

        let result = run(
            &h.context,
            &job(
                JobKind::Release,
                Some(team()),
                serde_json::json!({ "kind": "content", "refId": id.as_uuid() }),
            ),
        )
        .await
        .expect("the refund runs");

        assert_eq!(result["objectsRemoved"], serde_json::json!(0));
        assert!(h.objects.contains(&key));
    }

    /// The same question asked of `media`, which is the column a slideshow's objects hang off.
    #[tokio::test]
    async fn a_row_whose_media_list_is_populated_keeps_its_objects() {
        use looptake_core::{Format, RenderStatus};
        use looptake_db::content::MediaAsset;

        use crate::harness::{Harness, content_id, deck, job, team, workspace};
        use crate::jobs::JobKind;
        use crate::memory::content_row;

        let h = Harness::new();
        let id = content_id(50);
        let mut row = content_row(id, workspace(), Format::Slideshow, Some(deck()), 0);
        row.render_status = RenderStatus::Failed;
        row.media = vec![MediaAsset {
            kind: "image".to_owned(),
            url: "https://cdn.looptake.com/media/x.png".to_owned(),
            width: Some(1080),
            height: Some(1920),
            duration_ms: None,
            frame_ms: None,
        }];
        h.store.seed_content(team(), row);
        let key = put_object(&h, ObjectKind::Asset, id.as_uuid(), "abc.png").await;

        let result = run(
            &h.context,
            &job(
                JobKind::Release,
                Some(team()),
                serde_json::json!({ "kind": "content", "refId": id.as_uuid() }),
            ),
        )
        .await
        .expect("the refund runs");

        assert_eq!(result["objectsRemoved"], serde_json::json!(0));
        assert!(h.objects.contains(&key));
    }

    /// A refund for a subject that owns no object must not go looking for a content row.
    ///
    /// The influencer and content row share one uuid on purpose: a sweep that read the id and not
    /// the subject would delete this content row's render.
    #[tokio::test]
    async fn an_influencer_refund_sweeps_nothing_and_reads_no_content_row() {
        use looptake_core::{Format, InfluencerId, RenderStatus, VideoStatus};

        use crate::harness::{Harness, deck, job, team, workspace};
        use crate::jobs::JobKind;
        use crate::memory::content_row;
        use crate::ports::InfluencerSubject;

        let h = Harness::new();
        let id = InfluencerId::from_uuid(Uuid::from_u128(0xb047));
        let collision = looptake_core::ContentId::from_uuid(id.as_uuid());
        let mut row = content_row(
            collision,
            workspace(),
            Format::TalkingHead,
            Some(deck()),
            10,
        );
        row.render_status = RenderStatus::Failed;
        h.store.seed_content(team(), row);
        let sibling = put_object(&h, ObjectKind::Render, collision.as_uuid(), "abc.mp4").await;
        h.store.seed_influencer(
            team(),
            InfluencerSubject {
                id,
                workspace_id: workspace(),
                name: "Mara".to_owned(),
                image_url: "https://cdn.example/mara.jpg".to_owned(),
                description: None,
                gender: None,
                age: None,
                ethnicity: None,
                voice_id: None,
                status: VideoStatus::Processing,
                provider_job_id: None,
            },
        );
        // An influencer-kind object under the influencer's id must survive too.
        let key = put_object(&h, ObjectKind::Influencer, id.as_uuid(), "still.png").await;

        let result = run(
            &h.context,
            &job(
                JobKind::Release,
                Some(team()),
                serde_json::json!({ "kind": "influencer", "refId": id.as_uuid() }),
            ),
        )
        .await
        .expect("the refund runs");

        assert_eq!(result["objectsRemoved"], serde_json::json!(0));
        assert!(h.objects.contains(&key));
        assert!(
            h.objects.contains(&sibling),
            "a refund dispatched on the id rather than the subject swept a content row's render"
        );
    }

    /// A refund whose content row has gone is not an error and sweeps nothing.
    #[tokio::test]
    async fn a_refund_for_a_row_that_is_gone_sweeps_nothing() {
        use crate::harness::{Harness, content_id, job, team};
        use crate::jobs::JobKind;

        let h = Harness::new();
        let id = content_id(51);
        // Under the id of a missing row: with no workspace, a guessed prefix could hit other
        // tenants.
        let key = put_object(&h, ObjectKind::Render, id.as_uuid(), "abc.mp4").await;

        let result = run(
            &h.context,
            &job(
                JobKind::Release,
                Some(team()),
                serde_json::json!({ "kind": "content", "refId": id.as_uuid() }),
            ),
        )
        .await
        .expect("a missing row is not a reason to fail a refund");

        assert_eq!(result["objectsRemoved"], serde_json::json!(0));
        assert!(h.objects.contains(&key));
    }

    /// A Rust source with its comments and string contents blanked, byte offsets preserved.
    ///
    /// Used by the `CONTENT_OBJECT_KINDS` coverage test so a kind named in prose (for example "we
    /// do not write a `Deck`") is not read as a construction site; otherwise the test would push
    /// someone to sweep decks. The scan reads `apps/worker/src` only, skips `refund.rs` and each
    /// file's test module.
    fn code_only(source: &str) -> String {
        let bytes = source.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                // A raw string: `r`, any number of `#`, then a quote. Backslashes mean nothing
                // inside it.
                b'r' if raw_string_hashes(bytes, i).is_some() => {
                    let hashes = raw_string_hashes(bytes, i).unwrap_or(0);
                    let open = i + 1 + hashes + 1;
                    out.extend(std::iter::repeat_n(b' ', open - i));
                    i = open;
                    while i < bytes.len() {
                        if bytes[i] == b'"'
                            && bytes[i + 1..]
                                .iter()
                                .take(hashes)
                                .filter(|byte| **byte == b'#')
                                .count()
                                == hashes
                        {
                            out.extend(std::iter::repeat_n(b' ', 1 + hashes));
                            i += 1 + hashes;
                            break;
                        }
                        out.push(if bytes[i] == b'\n' { b'\n' } else { b' ' });
                        i += 1;
                    }
                }
                b'"' => {
                    out.push(b' ');
                    i += 1;
                    while i < bytes.len() {
                        if bytes[i] == b'\\' {
                            out.push(b' ');
                            out.push(b' ');
                            i += 2;
                            continue;
                        }
                        let done = bytes[i] == b'"';
                        out.push(if bytes[i] == b'\n' { b'\n' } else { b' ' });
                        i += 1;
                        if done {
                            break;
                        }
                    }
                }
                // Copied whole, so a character literal holding a quote never opens a string. A
                // lifetime has no closing quote and falls through.
                b'\'' if char_literal_end(source, i).is_some() => {
                    let end = char_literal_end(source, i).unwrap_or(i + 1);
                    out.extend_from_slice(&bytes[i..end]);
                    i = end;
                }
                b'/' if bytes.get(i + 1) == Some(&b'/') => {
                    while i < bytes.len() && bytes[i] != b'\n' {
                        out.push(b' ');
                        i += 1;
                    }
                }
                b'/' if bytes.get(i + 1) == Some(&b'*') => {
                    // Rust block comments nest, so count depth.
                    let mut depth = 1_usize;
                    out.extend_from_slice(b"  ");
                    i += 2;
                    while depth > 0 && i + 1 < bytes.len() {
                        if bytes[i] == b'/' && bytes[i + 1] == b'*' {
                            depth += 1;
                            out.extend_from_slice(b"  ");
                            i += 2;
                        } else if bytes[i] == b'*' && bytes[i + 1] == b'/' {
                            depth -= 1;
                            out.extend_from_slice(b"  ");
                            i += 2;
                        } else {
                            out.push(if bytes[i] == b'\n' { b'\n' } else { b' ' });
                            i += 1;
                        }
                    }
                    // Only an unterminated comment blanks the rest of the file.
                    if depth > 0 {
                        while i < bytes.len() {
                            out.push(if bytes[i] == b'\n' { b'\n' } else { b' ' });
                            i += 1;
                        }
                    }
                }
                byte => {
                    out.push(byte);
                    i += 1;
                }
            }
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    /// How many `#` a raw string opening at `at` uses, or `None` when `at` is not one.
    fn raw_string_hashes(bytes: &[u8], at: usize) -> Option<usize> {
        if bytes.get(at) != Some(&b'r') {
            return None;
        }
        // In `br"…"` the `b` falls through and the `r` opens the raw string here.
        let mut hashes = 0;
        while bytes.get(at + 1 + hashes) == Some(&b'#') {
            hashes += 1;
        }
        (bytes.get(at + 1 + hashes) == Some(&b'"')).then_some(hashes)
    }

    /// Where the character literal opening at `at` ends, or `None` when `at` opens a lifetime.
    ///
    /// The two are spelled the same; misreading a `'static` as a char literal would blank code up
    /// to the next quote.
    fn char_literal_end(source: &str, at: usize) -> Option<usize> {
        let rest = source.get(at + 1..)?;
        let mut chars = rest.char_indices();
        let (_, first) = chars.next()?;
        if first == '\\' {
            let mut escaped = false;
            for (offset, character) in rest.char_indices().skip(1) {
                if escaped {
                    escaped = false;
                } else if character == '\\' {
                    escaped = true;
                } else if character == '\'' {
                    return Some(at + 1 + offset + 1);
                }
            }
            return None;
        }
        let (offset, character) = chars.next()?;
        (character == '\'').then_some(at + 1 + offset + character.len_utf8())
    }

    #[test]
    fn the_kind_scanner_reads_code_and_not_prose() {
        // Test the stripping directly, one trap per source, so two mistakes cannot cancel.
        let mention = "ObjectKind::Deck";
        let live = "\nlet key = ObjectKind::Render;\n";
        let kinds = |source: &str| {
            let stripped = code_only(source);
            (
                stripped.contains(mention),
                stripped.contains("ObjectKind::Render"),
            )
        };

        assert_eq!(
            kinds(&format!(
                "/// this deliberately does NOT write an `{mention}`.{live}"
            )),
            (false, true),
            "a doc comment naming a kind was read as a construction site"
        );
        assert_eq!(
            kinds(&format!(
                "const WHY: &str = \"we never write {mention} here\";{live}"
            )),
            (false, true),
            "a string literal naming a kind was read as a construction site"
        );
        assert_eq!(
            kinds(&format!("// {mention}{live}")),
            (false, true),
            "a line comment was not stripped"
        );
        assert_eq!(
            kinds(&format!("/* outer /* {mention} */ still inside */{live}")),
            (false, true),
            "a nested block comment ended at the first close, so the text after it was read as \
             code"
        );
        assert_eq!(
            kinds(&format!("let raw = r#\"{mention}\"#;{live}")),
            (false, true),
            "a raw string was not stripped"
        );
        assert_eq!(
            kinds(&format!("let sep = '\"';\nlet s = \"x\";{live}")),
            (false, true),
            "a character literal holding a double quote opened a string and swallowed the code \
             after it"
        );
        assert_eq!(
            kinds(&format!("fn f<'a>(x: &'a str) -> &'a str {{ x }}{live}")),
            (false, true),
            "a lifetime was read as a character literal"
        );
        assert_eq!(
            kinds(&format!("let e = \"a \\\" {mention}\";{live}")),
            (false, true),
            "an escaped quote closed its own string, putting every later literal out of phase"
        );

        // A real construction site is still seen; a stripper that blanked everything would pass the
        // rest.
        assert_eq!(
            kinds(&format!("let deck = {mention};{live}")),
            (true, true),
            "the stripper blanked real code, so the whole scan is vacuous"
        );
    }

    #[test]
    fn the_kinds_this_crate_writes_under_a_content_id_are_exactly_the_kinds_it_sweeps() {
        use std::collections::BTreeSet;

        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).expect("the crate's own source tree") {
                let path = entry.expect("a directory entry").path();
                if path.is_dir() {
                    walk(&path, out);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    out.push(path);
                }
            }
        }

        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        walk(&root, &mut files);
        assert!(
            files.len() >= 15,
            "only {} sources found: a scan that stops matching must fail loudly rather than \
             report a clean sweep",
            files.len()
        );

        let mut found: BTreeSet<String> = BTreeSet::new();
        let mut sites = 0;
        for path in &files {
            if path.ends_with("refund.rs") {
                continue;
            }
            let source = std::fs::read_to_string(path).expect("a readable source");
            let production = source
                .split_once("\n#[cfg(test)]")
                .map_or(source.as_str(), |(before, _)| before);
            let production = code_only(production);
            let mut rest = production.as_str();
            while let Some(at) = rest.find("ObjectKind::") {
                rest = &rest[at + "ObjectKind::".len()..];
                let name: String = rest
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                if !name.is_empty() && name != "ALL" {
                    found.insert(name);
                    sites += 1;
                }
            }
        }

        assert!(
            sites >= 7,
            "only {sites} construction sites found; the three writers have seven between them"
        );
        let swept: BTreeSet<String> = CONTENT_OBJECT_KINDS
            .iter()
            .map(|kind| format!("{kind:?}"))
            .collect();
        assert_eq!(
            found, swept,
            "a kind this crate writes under a content id is not in CONTENT_OBJECT_KINDS, or a kind \
             in the list is written by nothing"
        );
    }

    #[test]
    fn a_release_needs_only_a_kind_and_a_ref() {
        // Turbo formats cost nothing, and the content row still has to stop saying `rendering`.
        let parsed: ReleasePayload = serde_json::from_value(serde_json::json!({
            "kind": "content",
            "refId": "0192f5a7-c114-4d2e-9b3a-5f6011223344"
        }))
        .expect("payload");
        assert_eq!(parsed.kind, "content");
        assert_eq!(parsed.reason, None);
    }
}
