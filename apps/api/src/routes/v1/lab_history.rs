//! The Lab's history: `GET /lab/runs` with its filters and cursor, and `PATCH /lab/items/{id}`,
//! which likes a take or records a download. See `0110_lab_history.sql`.

use axum::extract::State;
use axum::response::Response;
use looptake_core::{Clock as _, LabKind, WorkspaceId};
use looptake_db::lab::{ItemMarks, ItemStatus, RunCursor, RunFilter, RunQuery};
use serde_json::Value;
use uuid::Uuid;

use super::lab::{item_view, run_view};
use crate::envelope::{Envelope, ok, paged};
use crate::error::ApiError;
use crate::extract::{Body, Id, Query, Scoped};
use crate::routes::common;
use crate::state::AppState;

/// The longest `search` the listing takes, as `GET /assets` does.
const MAX_SEARCH: usize = 100;

/// The longest `model`: `lab_items_model_bounded`.
const MAX_MODEL: usize = 120;

#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListQuery {
    pub page: Option<u32>,
    pub limit: Option<u32>,
    pub workspace_id: Option<WorkspaceId>,
    pub cursor: Option<String>,
    pub kind: Option<String>,
    pub model: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub failed: Option<bool>,
    pub liked: Option<bool>,
    pub downloaded: Option<bool>,
    pub search: Option<String>,
}

/// A trimmed parameter, or `None` when it is absent or blank.
fn given(raw: Option<&str>) -> Option<&str> {
    raw.map(str::trim).filter(|value| !value.is_empty())
}

fn query_of(filter: &ListQuery) -> Result<RunQuery, ApiError> {
    let kinds = given(filter.kind.as_deref())
        .map(|raw| {
            raw.split(',')
                .map(|kind| {
                    kind.trim().parse::<LabKind>().map_err(|_| {
                        ApiError::Invalid("`kind` takes Lab run kinds, separated by commas.")
                    })
                })
                .collect::<Result<Vec<_>, _>>()
        })
        .transpose()?
        .unwrap_or_default();
    let model = given(filter.model.as_deref())
        .map(|raw| {
            if raw.chars().count() > MAX_MODEL {
                Err(ApiError::Invalid("`model` is too long."))
            } else {
                Ok(raw.to_owned())
            }
        })
        .transpose()?;
    let search = given(filter.search.as_deref())
        .map(|words| {
            if words.chars().count() > MAX_SEARCH {
                Err(ApiError::Invalid("`search` is too long."))
            } else {
                Ok(words.to_owned())
            }
        })
        .transpose()?;
    let from = given(filter.from.as_deref())
        .map(|raw| common::instant(raw, "from"))
        .transpose()?;
    let to = given(filter.to.as_deref())
        .map(|raw| common::instant(raw, "to"))
        .transpose()?;
    if let (Some(from), Some(to)) = (from, to)
        && from >= to
    {
        return Err(ApiError::Invalid("`from` must be before `to`."));
    }
    let after = given(filter.cursor.as_deref())
        .map(|raw| {
            RunCursor::decode(raw).ok_or(ApiError::Invalid(
                "`cursor` is not one this listing gave. Send `nextCursor` as it came.",
            ))
        })
        .transpose()?;
    Ok(RunQuery {
        filter: RunFilter {
            kinds,
            model,
            from,
            to,
            failed: filter.failed,
            liked: filter.liked,
            downloaded: filter.downloaded,
            search,
        },
        after,
        page: common::PageQuery {
            page: filter.page,
            limit: filter.limit,
        }
        .page(),
    })
}

/// `GET /lab/runs`: one workspace's runs, newest first, filtered. `pagination.nextCursor` starts
/// the next page; with `cursor`, `page` is ignored.
pub async fn list(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::GenerationsRead>,
    Query(filter): Query<ListQuery>,
) -> Result<Response, ApiError> {
    let query = query_of(&filter)?;
    let workspace = common::workspace(&state, &auth, filter.workspace_id).await?;
    let page = state.store.lab_runs(auth.team, workspace.id, query).await?;
    let mut envelope = paged(page.runs, |row| run_view(&row));
    if let Some(pagination) = envelope.pagination.as_mut() {
        pagination.next_cursor = Some(page.next.map(RunCursor::encode));
    }
    Ok(Envelope::respond(envelope, axum::http::StatusCode::OK))
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MarkBody {
    pub liked: Option<bool>,
    pub downloaded: Option<bool>,
}

/// `PATCH /lab/items/{id}`: like a take, take the like back, or record a download. A take's
/// library copies follow its liked mark.
pub async fn mark(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::GenerationsWrite>,
    Id(id): Id<Uuid>,
    Body(body): Body<MarkBody>,
) -> Result<Response, ApiError> {
    if body.downloaded == Some(false) {
        return Err(ApiError::Invalid(
            "`downloaded` can only be true: it records a download.",
        ));
    }
    if body.liked.is_none() && body.downloaded.is_none() {
        return Err(ApiError::Invalid("Send `liked`, `downloaded` or both."));
    }
    let (run, item) = state.store.lab_item(auth.team, id).await?;
    auth.may_reach(run.workspace_id)?;
    let unfinished = || {
        ApiError::Conflict(
            "Only a succeeded take can be liked or downloaded. Wait for it to finish.",
        )
    };
    if item.status != ItemStatus::Succeeded {
        return Err(unfinished());
    }
    let marks = ItemMarks {
        liked: body.liked,
        downloaded_at: body.downloaded.map(|_| state.clock.now()),
    };
    let item = state
        .store
        .mark_lab_item(auth.team, id, marks)
        .await?
        .ok_or_else(unfinished)?;
    let mut view = item_view(&item);
    if let Value::Object(fields) = &mut view {
        fields.insert("runId".to_owned(), serde_json::json!(run.id));
    }
    Ok(ok(view))
}

#[cfg(test)]
mod tests {
    use looptake_core::{LabKind, TeamId, UsageKind, WorkspaceId};
    use looptake_db::lab::{ITEM_REF_KIND, ItemStatus, NewLabItem, NewLabRun, PURPOSE_RUN};
    use serde_json::json;
    use uuid::Uuid;

    use crate::store::{LabItemReservation, LabReservation, LabStore as _, Reservation};
    use crate::testing::Harness;

    /// One run on the store, as `POST /lab/runs` writes it, with an item per model.
    async fn run_on(
        harness: &Harness,
        team: TeamId,
        workspace: WorkspaceId,
        kind: LabKind,
        prompt: &str,
        models: &[&str],
    ) -> (Uuid, Vec<Uuid>) {
        let run_id = Uuid::new_v4();
        let (_, terms) = crate::routes::common::terms(&harness.state, team)
            .await
            .expect("terms");
        let items: Vec<LabItemReservation> = models
            .iter()
            .map(|model| {
                let id = Uuid::new_v4();
                LabItemReservation {
                    item: NewLabItem {
                        id,
                        run_id,
                        model: (*model).to_owned(),
                        tier: "480p".to_owned(),
                        seed: None,
                        quote_micros: 10,
                        reserved_micros: 10,
                        lane: looptake_core::Lane::Metered,
                        params: json!({}),
                    },
                    reservation: Reservation {
                        entry_id: Uuid::new_v4(),
                        kind: UsageKind::Lab,
                        lane: looptake_core::Lane::Metered,
                        micros: 10,
                        terms,
                        ref_id: id,
                        ref_kind: ITEM_REF_KIND,
                    },
                    job: crate::jobs::lab_item(
                        looptake_core::JobId::from_uuid(Uuid::new_v4()),
                        workspace,
                        id,
                    ),
                }
            })
            .collect();
        let ids = items.iter().map(|item| item.item.id).collect();
        harness
            .store
            .start_lab_run(
                team,
                LabReservation {
                    run: NewLabRun {
                        id: run_id,
                        workspace_id: workspace,
                        kind,
                        prompt: prompt.to_owned(),
                        draft: false,
                        purpose: PURPOSE_RUN,
                        source_item_id: None,
                        params: json!({}),
                    },
                    items,
                    queue_limit: 100,
                },
            )
            .await
            .expect("affordable");
        (run_id, ids)
    }

    async fn run(
        harness: &Harness,
        kind: LabKind,
        prompt: &str,
        models: &[&str],
    ) -> (Uuid, Vec<Uuid>) {
        let made = run_on(
            harness,
            harness.team,
            harness.workspace,
            kind,
            prompt,
            models,
        )
        .await;
        harness.clock.advance(chrono::TimeDelta::seconds(1));
        made
    }

    fn succeed(harness: &Harness, item: Uuid) {
        harness.store.settle_lab_item(item, ItemStatus::Succeeded);
        harness.store.with_lab_item(item, |row| {
            row.outputs =
                json!([{ "url": "https://cdn.looptake.com/media/take.mp4", "kind": "video" }]);
        });
    }

    fn ids(reply: &crate::testing::Reply) -> Vec<String> {
        reply.body()["data"]
            .as_array()
            .expect("a list")
            .iter()
            .map(|run| run["id"].as_str().expect("an id").to_owned())
            .collect()
    }

    const SEEDANCE: &str = "bytedance/seedance-2.5";
    const KLING: &str = "kling/kling-3";

    #[tokio::test]
    async fn a_take_is_liked_unliked_and_its_download_recorded() {
        let harness = Harness::new().await;
        let (run_id, items) = run(&harness, LabKind::Video, "a fox", &[SEEDANCE]).await;
        let path = format!("/api/v1/lab/items/{}", items[0]);

        let early = harness.patch(&path, json!({ "liked": true })).await;
        assert_eq!(early.status, 409, "a queued take has nothing to like");

        succeed(&harness, items[0]);
        let liked = harness.patch(&path, json!({ "liked": true })).await;
        assert_eq!(liked.status, 200, "{}", liked.text());
        assert_eq!(liked.body()["data"]["liked"], true);
        assert_eq!(liked.body()["data"]["runId"], json!(run_id));
        assert!(liked.body()["data"]["downloadedAt"].is_null());

        let downloaded = harness.patch(&path, json!({ "downloaded": true })).await;
        assert_eq!(downloaded.status, 200);
        assert_eq!(downloaded.body()["data"]["liked"], true, "the like stays");
        assert_eq!(
            downloaded.body()["data"]["downloadedAt"],
            json!(crate::routes::view::stamp(harness.state.clock.now()))
        );

        let unliked = harness.patch(&path, json!({ "liked": false })).await;
        assert_eq!(unliked.body()["data"]["liked"], false);
        assert!(
            !unliked.body()["data"]["downloadedAt"].is_null(),
            "the download stays"
        );

        let listed = harness.get(&format!("/api/v1/lab/runs/{run_id}")).await;
        assert_eq!(listed.body()["data"]["items"][0]["liked"], false);
        assert!(!listed.body()["data"]["items"][0]["downloadedAt"].is_null());
    }

    #[tokio::test]
    async fn a_mark_must_say_what_it_changes() {
        let harness = Harness::new().await;
        let (_, items) = run(&harness, LabKind::Video, "a fox", &[SEEDANCE]).await;
        succeed(&harness, items[0]);
        let path = format!("/api/v1/lab/items/{}", items[0]);
        for body in [
            json!({}),
            json!({ "downloaded": false }),
            json!({ "liked": "yes" }),
            json!({ "starred": true }),
        ] {
            let refused = harness.patch(&path, body.clone()).await;
            assert_eq!(refused.status, 400, "{body}: {}", refused.text());
        }
        let missing = harness
            .patch(
                &format!("/api/v1/lab/items/{}", Uuid::new_v4()),
                json!({ "liked": true }),
            )
            .await;
        assert_eq!(missing.status, 404);
    }

    #[tokio::test]
    async fn liking_a_take_likes_its_library_copy_and_the_copy_likes_the_take() {
        let harness = Harness::new().await;
        let (_, items) = run(&harness, LabKind::Video, "a fox", &[SEEDANCE]).await;
        succeed(&harness, items[0]);
        let asset = looptake_core::AssetId::from_uuid(Uuid::new_v4());
        let now = harness.state.clock.now();
        harness.store.put_asset(looptake_db::assets::Asset {
            id: asset,
            workspace_id: harness.workspace,
            kind: looptake_db::AssetKind::Video,
            category: None,
            name: "a fox".to_owned(),
            url: "https://cdn.looptake.com/media/take.mp4".to_owned(),
            url_expires_at: None,
            storage_key: None,
            bytes: None,
            width: None,
            height: None,
            duration_ms: None,
            checksum: None,
            turbo_enabled: false,
            source: looptake_db::AssetSource::Lab,
            liked: false,
            lab_item_id: Some(items[0]),
            created_at: now,
            updated_at: now,
        });
        let path = format!("/api/v1/lab/items/{}", items[0]);
        assert_eq!(
            harness.patch(&path, json!({ "liked": true })).await.status,
            200
        );
        assert!(harness.store.asset_row(asset).expect("the copy").liked);

        let unliked = harness
            .patch(
                &format!("/api/v1/assets/{asset}"),
                json!({ "liked": false }),
            )
            .await;
        assert_eq!(unliked.status, 200, "{}", unliked.text());
        let take = harness
            .store
            .lab_item_rows()
            .into_iter()
            .find(|row| row.id == items[0])
            .expect("the take");
        assert!(!take.liked);
    }

    #[tokio::test]
    async fn another_team_cannot_like_or_list_a_take() {
        let harness = Harness::new().await;
        let (_, theirs) = run_on(
            &harness,
            harness.other_team,
            harness.other_workspace,
            LabKind::Video,
            "their fox",
            &[SEEDANCE],
        )
        .await;
        succeed(&harness, theirs[0]);
        let refused = harness
            .patch(
                &format!("/api/v1/lab/items/{}", theirs[0]),
                json!({ "liked": true }),
            )
            .await;
        assert_eq!(refused.status, 404);
        let refused = harness
            .patch(
                &format!("/api/v1/lab/items/{}", theirs[0]),
                json!({ "downloaded": true }),
            )
            .await;
        assert_eq!(refused.status, 404);
        let row = harness
            .store
            .lab_item_rows()
            .into_iter()
            .find(|row| row.id == theirs[0])
            .expect("their take");
        assert!(
            !row.liked && row.downloaded_at.is_none(),
            "nothing was written"
        );

        let mine = harness.get("/api/v1/lab/runs").await;
        assert_eq!(mine.status, 200);
        assert!(ids(&mine).is_empty(), "{}", mine.text());
        let elsewhere = harness
            .get(&format!(
                "/api/v1/lab/runs?workspaceId={}",
                harness.other_workspace
            ))
            .await;
        assert_eq!(elsewhere.status, 404);
    }

    #[tokio::test]
    async fn a_cursor_neither_repeats_nor_skips_a_run_when_new_ones_start() {
        let harness = Harness::new().await;
        let mut made = Vec::new();
        for index in 0..5 {
            made.push(
                run(
                    &harness,
                    LabKind::Video,
                    &format!("take {index}"),
                    &[SEEDANCE],
                )
                .await
                .0,
            );
        }
        let first = harness.get("/api/v1/lab/runs?limit=2").await;
        assert_eq!(first.status, 200);
        assert_eq!(ids(&first), [made[4].to_string(), made[3].to_string()]);
        let pagination = &first.body()["pagination"];
        assert_eq!(pagination["total"], 5);
        let cursor = pagination["nextCursor"]
            .as_str()
            .expect("a next page")
            .to_owned();

        // Two runs start between the pages. An offset would show run 3 again; the cursor does not.
        run(&harness, LabKind::Video, "newer", &[SEEDANCE]).await;
        run(&harness, LabKind::Video, "newest", &[SEEDANCE]).await;
        let second = harness
            .get(&format!("/api/v1/lab/runs?limit=2&page=7&cursor={cursor}"))
            .await;
        assert_eq!(ids(&second), [made[2].to_string(), made[1].to_string()]);
        let cursor = second.body()["pagination"]["nextCursor"]
            .as_str()
            .expect("one more")
            .to_owned();
        let last = harness
            .get(&format!("/api/v1/lab/runs?limit=2&cursor={cursor}"))
            .await;
        assert_eq!(ids(&last), [made[0].to_string()]);
        assert!(last.body()["pagination"]["nextCursor"].is_null());

        // Runs in one instant still page in a total order: by id.
        harness.clock.advance(chrono::TimeDelta::hours(1));
        let mut tied = Vec::new();
        for index in 0..3 {
            tied.push(
                run_on(
                    &harness,
                    harness.team,
                    harness.workspace,
                    LabKind::Image,
                    &format!("tie {index}"),
                    &[SEEDANCE],
                )
                .await
                .0,
            );
        }
        tied.sort_unstable_by(|a, b| b.cmp(a));
        let mut seen = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let path = match &cursor {
                Some(next) => format!("/api/v1/lab/runs?kind=image&limit=1&cursor={next}"),
                None => "/api/v1/lab/runs?kind=image&limit=1".to_owned(),
            };
            let page = harness.get(&path).await;
            seen.extend(ids(&page));
            match page.body()["pagination"]["nextCursor"].as_str() {
                Some(next) => cursor = Some(next.to_owned()),
                None => break,
            }
        }
        assert_eq!(seen, tied.iter().map(Uuid::to_string).collect::<Vec<_>>());
    }

    #[tokio::test]
    async fn a_bad_cursor_or_filter_is_a_400() {
        let harness = Harness::new().await;
        for query in [
            "cursor=yesterday",
            "kind=hologram",
            "kind=video,,image",
            "from=last-week",
            "from=2026-10-30T00:00:00Z&to=2026-10-29T00:00:00Z",
            "liked=maybe",
            &format!("search={}", "a".repeat(101)),
            &format!("model={}", "m".repeat(121)),
        ] {
            let refused = harness.get(&format!("/api/v1/lab/runs?{query}")).await;
            assert_eq!(refused.status, 400, "{query}: {}", refused.text());
        }
        let blank = harness
            .get("/api/v1/lab/runs?kind=&search=%20&cursor=")
            .await;
        assert_eq!(
            blank.status,
            200,
            "blank filters are no filters: {}",
            blank.text()
        );
    }

    #[tokio::test]
    async fn each_filter_narrows_the_history_on_the_server() {
        let harness = Harness::new().await;
        let (fox, fox_items) = run(
            &harness,
            LabKind::Video,
            "A fox on a SKATEBOARD",
            &[SEEDANCE, KLING],
        )
        .await;
        let (owl, owl_items) =
            run(&harness, LabKind::Image, "an owl at 50%_off", &[SEEDANCE]).await;
        let (rain, rain_items) = run(&harness, LabKind::Video, "rain on glass", &[KLING]).await;
        let (queued, _) = run(&harness, LabKind::Video, "still waiting", &[KLING]).await;
        succeed(&harness, fox_items[0]);
        harness
            .store
            .settle_lab_item(fox_items[1], ItemStatus::Failed);
        succeed(&harness, owl_items[0]);
        harness
            .store
            .settle_lab_item(rain_items[0], ItemStatus::Failed);
        let path = format!("/api/v1/lab/items/{}", fox_items[0]);
        assert_eq!(
            harness.patch(&path, json!({ "liked": true })).await.status,
            200
        );
        let path = format!("/api/v1/lab/items/{}", owl_items[0]);
        assert_eq!(
            harness
                .patch(&path, json!({ "downloaded": true }))
                .await
                .status,
            200
        );

        let listed = |query: &str| {
            let path = format!("/api/v1/lab/runs?{query}");
            let harness = &harness;
            async move {
                let reply = harness.get(&path).await;
                assert_eq!(reply.status, 200, "{path}: {}", reply.text());
                assert_eq!(
                    reply.body()["pagination"]["total"],
                    json!(ids(&reply).len()),
                    "the total counts the filtered runs"
                );
                ids(&reply)
            }
        };
        let s = |ids: &[Uuid]| ids.iter().map(Uuid::to_string).collect::<Vec<_>>();

        assert_eq!(listed("").await, s(&[queued, rain, owl, fox]));
        assert_eq!(listed("kind=image").await, s(&[owl]));
        assert_eq!(
            listed("kind=image,%20video&search=o").await,
            s(&[rain, owl, fox])
        );
        assert_eq!(
            listed(&format!("model={KLING}")).await,
            s(&[queued, rain, fox])
        );
        assert_eq!(
            listed("failed=false").await,
            s(&[queued, owl, fox]),
            "a run with one good take stays"
        );
        assert_eq!(listed("failed=true").await, s(&[rain]));
        assert_eq!(listed("liked=true").await, s(&[fox]));
        assert_eq!(listed("downloaded=true").await, s(&[owl]));
        assert_eq!(
            listed("downloaded=false&liked=false").await,
            s(&[queued, rain])
        );
        assert_eq!(listed("search=skateboard").await, s(&[fox]));
        assert_eq!(listed("search=50%25_off").await, s(&[owl]));
        assert_eq!(listed("search=50%25").await, s(&[owl]));
        assert!(
            listed("search=5_%25").await.is_empty(),
            "wildcards are literal"
        );
        let start = harness.state.clock.now() - chrono::TimeDelta::seconds(4);
        let from = crate::routes::view::stamp(start + chrono::TimeDelta::seconds(1));
        let to = crate::routes::view::stamp(start + chrono::TimeDelta::seconds(3));
        assert_eq!(
            listed(&format!("from={from}&to={to}")).await,
            s(&[rain, owl]),
            "from is inclusive and to exclusive"
        );
        assert_eq!(
            listed(&format!("kind=video&failed=false&model={SEEDANCE}")).await,
            s(&[fox])
        );
    }
}
