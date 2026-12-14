//! `/series`: productions that share a bible. An episode is a production made with `seriesId`;
//! it gets the next episode number, and its Director reads the bible.

use axum::extract::State;
use axum::response::Response;
use looptake_core::WorkspaceId;
use looptake_core::production::series::Bible;
use looptake_db::productions::{ListFilter, Series};
use uuid::Uuid;

use super::productions::view::series_view;
use crate::envelope::{created, ok};
use crate::error::ApiError;
use crate::extract::{Body, Id, Query, Scoped};
use crate::routes::common;
use crate::state::AppState;

/// The longest series title, in characters.
const MAX_TITLE_CHARS: usize = 120;

#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListQuery {
    pub workspace_id: Option<WorkspaceId>,
}

/// `GET /series`.
pub async fn list(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::GenerationsRead>,
    Query(query): Query<ListQuery>,
) -> Result<Response, ApiError> {
    let workspace = common::workspace(&state, &auth, query.workspace_id).await?;
    let rows = state
        .store
        .series_list(auth.team, workspace.id, looptake_db::productions::MAX_LIST)
        .await?;
    Ok(ok(rows
        .iter()
        .map(|series| series_view(series, None))
        .collect::<Vec<_>>()))
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SeriesBody {
    pub title: Option<String>,
    pub bible: Option<Bible>,
    pub workspace_id: Option<WorkspaceId>,
}

fn title_of(title: Option<&str>) -> Result<String, ApiError> {
    common::required_text(
        title,
        MAX_TITLE_CHARS,
        "`title` is required.",
        "`title` is longer than 120 characters.",
    )
}

fn bible_of(bible: Bible) -> Result<Bible, ApiError> {
    bible.check().map_err(|error| match error {
        looptake_core::production::series::BibleError::Premise => ApiError::Invalid(
            "The bible's `premise` is required, and the premise and tone are at most 2,000 \
             characters.",
        ),
        looptake_core::production::series::BibleError::TooMany => ApiError::Invalid(
            "A bible keeps at most 40 running jokes, 40 rules and 12 cast members.",
        ),
    })?;
    Ok(bible)
}

/// `POST /series`.
pub async fn create(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::GenerationsWrite>,
    Body(body): Body<SeriesBody>,
) -> Result<Response, ApiError> {
    let workspace = common::workspace(&state, &auth, body.workspace_id).await?;
    let title = title_of(body.title.as_deref())?;
    let mut bible = bible_of(
        body.bible
            .ok_or(ApiError::Invalid("`bible` is required."))?,
    )?;
    // Episodes are remembered as they are made, never sent.
    bible.episodes.clear();
    let now = state.clock.now();
    let series = state
        .store
        .create_series(
            auth.team,
            Series {
                id: looptake_core::uuid_v4(state.entropy.as_ref()),
                workspace_id: workspace.id,
                title,
                bible,
                created_at: now,
                updated_at: now,
            },
        )
        .await?;
    Ok(created(series_view(&series, Some(&[]))))
}

/// `GET /series/{id}`: the series, its bible and its episodes.
pub async fn fetch(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::GenerationsRead>,
    Id(id): Id<Uuid>,
) -> Result<Response, ApiError> {
    let series = state.store.series(auth.team, id).await?;
    auth.may_reach(series.workspace_id)?;
    let episodes = state
        .store
        .productions(
            auth.team,
            series.workspace_id,
            ListFilter {
                series: Some(id),
                status: None,
                limit: looptake_db::productions::MAX_LIST,
            },
        )
        .await?;
    Ok(ok(series_view(&series, Some(&episodes))))
}

/// `PATCH /series/{id}`: change the title or the bible. The episode notes stay.
pub async fn update(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::GenerationsWrite>,
    Id(id): Id<Uuid>,
    Body(body): Body<SeriesBody>,
) -> Result<Response, ApiError> {
    if body.workspace_id.is_some() {
        return Err(ApiError::Invalid(
            "A series cannot move to another workspace.",
        ));
    }
    let mut series = state.store.series(auth.team, id).await?;
    auth.may_reach(series.workspace_id)?;
    if body.title.is_some() {
        series.title = title_of(body.title.as_deref())?;
    }
    if let Some(bible) = body.bible {
        let episodes = std::mem::take(&mut series.bible.episodes);
        series.bible = Bible {
            episodes,
            ..bible_of(bible)?
        };
    }
    let saved = state.store.save_series(auth.team, &series).await?;
    Ok(ok(series_view(&saved, None)))
}
