//! Productions and series. See `0140_productions.sql` and [`looptake_core::production`].
//!
//! A production is one row: the columns a list filters by, and `doc`, the whole production as
//! JSON. A save names the revision it read; a row changed since is not found by the update, and
//! the save is refused with [`DbError::Conflict`] on [`REVISION_CONFLICT`].

use chrono::{DateTime, Utc};
use looptake_core::WorkspaceId;
use looptake_core::production::cast::{CastMember, ElementKind};
use looptake_core::production::series::Bible;
use looptake_core::production::{Production, ProductionStatus};
use serde_json::Value;
use uuid::Uuid;

use crate::elements::{Likeness, NewElement, Origin};
use crate::error::{DbError, Result};
use crate::pool::TeamScope;
use crate::row::RowExt as _;
use looptake_core::ElementId;
use looptake_core::element::Handle;

/// The most productions or series a list reads.
pub const MAX_LIST: u32 = 100;

/// The constraint name a save that lost a race is refused with.
pub const REVISION_CONFLICT: &str = "productions_revision";

macro_rules! production_columns {
    () => {
        "id, workspace_id, series_id, episode, title, template, status, revision, doc, \
         created_at, updated_at"
    };
}

const INSERT_PRODUCTION: &str = concat!(
    "insert into productions (id, team_id, workspace_id, series_id, episode, title, template, \
     status, doc) values ($1, $2, $3, $4, $5, $6, $7, $8, $9) returning ",
    production_columns!()
);

const SELECT_PRODUCTION: &str = concat!(
    "select ",
    production_columns!(),
    " from productions where id = $1"
);

const LOCK_PRODUCTION: &str = concat!(
    "select ",
    production_columns!(),
    " from productions where id = $1 for update"
);

const SELECT_PRODUCTIONS: &str = concat!(
    "select ",
    production_columns!(),
    " from productions where workspace_id = $1 \
     and ($2::uuid is null or series_id = $2) and ($3::text is null or status = $3) \
     order by updated_at desc, id desc limit $4"
);

const SAVE_PRODUCTION: &str = concat!(
    "update productions set series_id = $3, episode = $4, title = $5, status = $6, doc = $7, \
     revision = revision + 1 where id = $1 and revision = $2 returning ",
    production_columns!()
);

const DELETE_PRODUCTION: &str = "delete from productions where id = $1";

const NEXT_EPISODE: &str =
    "select coalesce(max(episode), 0) + 1 as next from productions where series_id = $1";

macro_rules! series_columns {
    () => {
        "id, workspace_id, title, bible, created_at, updated_at"
    };
}

const INSERT_SERIES: &str = concat!(
    "insert into series (id, team_id, workspace_id, title, bible) values ($1, $2, $3, $4, $5) \
     returning ",
    series_columns!()
);

const SELECT_SERIES: &str = concat!("select ", series_columns!(), " from series where id = $1");

const SELECT_SERIES_LIST: &str = concat!(
    "select ",
    series_columns!(),
    " from series where workspace_id = $1 order by updated_at desc, id desc limit $2"
);

const SAVE_SERIES: &str = concat!(
    "update series set title = $2, bible = $3 where id = $1 returning ",
    series_columns!()
);

/// What a production list is narrowed to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ListFilter {
    pub series: Option<Uuid>,
    pub status: Option<ProductionStatus>,
    pub limit: u32,
}

/// One series.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Series {
    pub id: Uuid,
    pub workspace_id: WorkspaceId,
    pub title: String,
    pub bible: Bible,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

fn doc_of(production: &Production) -> Result<Value> {
    serde_json::to_value(production).map_err(|error| DbError::InvalidRow {
        detail: format!("a production does not serialise: {error}"),
    })
}

fn map_production(row: &sqlx::postgres::PgRow) -> Result<Production> {
    let mut production: Production = row.json("doc")?;
    // The columns win over the same fields in `doc`.
    production.id = row.col("id")?;
    production.workspace_id = row.id("workspace_id")?;
    production.series_id = row.col("series_id")?;
    production.episode = row
        .col::<Option<i32>>("episode")?
        .and_then(|episode| u32::try_from(episode).ok());
    production.title = row.col("title")?;
    production.template = row.col("template")?;
    production.revision = row.col("revision")?;
    production.created_at = row.col("created_at")?;
    production.updated_at = row.col("updated_at")?;
    Ok(production)
}

fn map_series(row: &sqlx::postgres::PgRow) -> Result<Series> {
    Ok(Series {
        id: row.col("id")?,
        workspace_id: row.id("workspace_id")?,
        title: row.col("title")?,
        bible: row.json("bible")?,
        created_at: row.col("created_at")?,
        updated_at: row.col("updated_at")?,
    })
}

fn episode_column(production: &Production) -> Option<i32> {
    production
        .episode
        .and_then(|episode| i32::try_from(episode).ok())
}

/// Insert a production.
///
/// # Errors
///
/// The database's.
pub async fn create(scope: &mut TeamScope<'_>, production: &Production) -> Result<Production> {
    let row = sqlx::query(INSERT_PRODUCTION)
        .bind(production.id)
        .bind(scope.team().as_uuid())
        .bind(production.workspace_id.as_uuid())
        .bind(production.series_id)
        .bind(episode_column(production))
        .bind(production.title.trim())
        .bind(&production.template)
        .bind(production.status().as_str())
        .bind(doc_of(production)?)
        .fetch_one(scope.conn())
        .await?;
    map_production(&row)
}

/// One production.
///
/// # Errors
///
/// [`DbError::NotFound`] when this tenant has no such production; otherwise the database's.
pub async fn get(scope: &mut TeamScope<'_>, id: Uuid) -> Result<Production> {
    let row = sqlx::query(SELECT_PRODUCTION)
        .bind(id)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map_production(&row)
}

/// One production, locked to the end of the transaction.
///
/// # Errors
///
/// [`DbError::NotFound`] when this tenant has no such production; otherwise the database's.
pub async fn lock(scope: &mut TeamScope<'_>, id: Uuid) -> Result<Production> {
    let row = sqlx::query(LOCK_PRODUCTION)
        .bind(id)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map_production(&row)
}

/// A workspace's productions, newest change first.
///
/// # Errors
///
/// The database's.
pub async fn list(
    scope: &mut TeamScope<'_>,
    workspace: WorkspaceId,
    filter: ListFilter,
) -> Result<Vec<Production>> {
    let rows = sqlx::query(SELECT_PRODUCTIONS)
        .bind(workspace.as_uuid())
        .bind(filter.series)
        .bind(filter.status.map(ProductionStatus::as_str))
        .bind(i64::from(filter.limit.clamp(1, MAX_LIST)))
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(map_production).collect()
}

/// Write a production read at `production.revision`, and bump the revision.
///
/// # Errors
///
/// [`DbError::Conflict`] on [`REVISION_CONFLICT`] when it changed since it was read,
/// [`DbError::NotFound`] when it is gone; otherwise the database's.
pub async fn save(scope: &mut TeamScope<'_>, production: &Production) -> Result<Production> {
    let row = sqlx::query(SAVE_PRODUCTION)
        .bind(production.id)
        .bind(production.revision)
        .bind(production.series_id)
        .bind(episode_column(production))
        .bind(production.title.trim())
        .bind(production.status().as_str())
        .bind(doc_of(production)?)
        .fetch_optional(scope.conn())
        .await?;
    if let Some(row) = row {
        return map_production(&row);
    }
    // Tell a lost race from a deleted row.
    get(scope, production.id).await?;
    Err(DbError::Conflict {
        constraint: REVISION_CONFLICT.to_owned(),
    })
}

/// Delete a production. `false` when there was nothing to delete.
///
/// # Errors
///
/// The database's.
pub async fn delete(scope: &mut TeamScope<'_>, id: Uuid) -> Result<bool> {
    let done = sqlx::query(DELETE_PRODUCTION)
        .bind(id)
        .execute(scope.conn())
        .await?;
    Ok(done.rows_affected() > 0)
}

/// The number the next episode of a series gets.
///
/// # Errors
///
/// The database's.
pub async fn next_episode(scope: &mut TeamScope<'_>, series: Uuid) -> Result<u32> {
    let row = sqlx::query(NEXT_EPISODE)
        .bind(series)
        .fetch_one(scope.conn())
        .await?;
    let next: i32 = row.col("next")?;
    Ok(u32::try_from(next).unwrap_or(1))
}

/// Insert a series.
///
/// # Errors
///
/// The database's.
pub async fn create_series(scope: &mut TeamScope<'_>, series: &Series) -> Result<Series> {
    let row = sqlx::query(INSERT_SERIES)
        .bind(series.id)
        .bind(scope.team().as_uuid())
        .bind(series.workspace_id.as_uuid())
        .bind(series.title.trim())
        .bind(bible_json(&series.bible)?)
        .fetch_one(scope.conn())
        .await?;
    map_series(&row)
}

fn bible_json(bible: &Bible) -> Result<Value> {
    serde_json::to_value(bible).map_err(|error| DbError::InvalidRow {
        detail: format!("a bible does not serialise: {error}"),
    })
}

/// One series.
///
/// # Errors
///
/// [`DbError::NotFound`] when this tenant has no such series; otherwise the database's.
pub async fn get_series(scope: &mut TeamScope<'_>, id: Uuid) -> Result<Series> {
    let row = sqlx::query(SELECT_SERIES)
        .bind(id)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map_series(&row)
}

/// A workspace's series, newest change first.
///
/// # Errors
///
/// The database's.
pub async fn list_series(
    scope: &mut TeamScope<'_>,
    workspace: WorkspaceId,
    limit: u32,
) -> Result<Vec<Series>> {
    let rows = sqlx::query(SELECT_SERIES_LIST)
        .bind(workspace.as_uuid())
        .bind(i64::from(limit.clamp(1, MAX_LIST)))
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(map_series).collect()
}

/// Write a series' title and bible.
///
/// # Errors
///
/// [`DbError::NotFound`] when this tenant has no such series; otherwise the database's.
pub async fn save_series(scope: &mut TeamScope<'_>, series: &Series) -> Result<Series> {
    let row = sqlx::query(SAVE_SERIES)
        .bind(series.id)
        .bind(series.title.trim())
        .bind(bible_json(&series.bible)?)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map_series(&row)
}

// ── the cast library ────────────────────────────────────────────────────────
//
// Elements are read by id from `elements` (`0155`), at their current versions. A member the
// Director added is saved as a new element under its own id.

/// An Element as a production uses it: its name, description, best picture and voice.
#[must_use]
pub fn member_of(element: &crate::elements::Element) -> CastMember {
    use looptake_core::element::{ElementKind as Kind, ElementVoice};
    let body = &element.version.body;
    CastMember {
        element: element.id.as_uuid(),
        kind: match element.kind {
            Kind::Character => ElementKind::Character,
            Kind::Location => ElementKind::Location,
            Kind::Product => ElementKind::Product,
            Kind::Voice => ElementKind::Voice,
            Kind::Prop | Kind::Outfit | Kind::Style => ElementKind::Prop,
        },
        name: body.name.clone(),
        description: body.description.clone(),
        image_url: body.cover().map(|image| image.url.clone()),
        voice: body.voice.as_ref().map(|voice| match voice {
            ElementVoice::Stock { voice, .. } => voice.clone(),
            ElementVoice::Clone { sample_url, .. } => sample_url.clone(),
        }),
        sheet: None,
    }
}

/// The handles a new member may take, in order: its name's, then numbered.
#[must_use]
pub fn handle_candidates(member: &CastMember) -> Vec<String> {
    let base = Handle::suggest(&member.name);
    (1..=20)
        .map(|n| {
            if n == 1 {
                base.as_str().to_owned()
            } else {
                base.numbered(n).as_str().to_owned()
            }
        })
        .collect()
}

/// The element a new member is saved as, under its own id and `handle`: invented, made from a
/// script.
///
/// # Errors
///
/// [`DbError::InvalidRow`] for a member that is not a valid element, such as a voice with no
/// recording.
pub fn element_of(
    workspace: WorkspaceId,
    member: &CastMember,
    handle: Handle,
) -> Result<NewElement> {
    use looptake_core::element::{
        ElementBody, ElementImage, ElementKind as Kind, ElementVoice, View,
    };
    let kind = match member.kind {
        ElementKind::Character => Kind::Character,
        ElementKind::Location => Kind::Location,
        ElementKind::Prop => Kind::Prop,
        ElementKind::Product => Kind::Product,
        ElementKind::Voice => Kind::Voice,
    };
    let https = |url: &Option<String>| url.clone().filter(|url| url.starts_with("https://"));
    let body = ElementBody {
        name: member
            .name
            .chars()
            .take(looptake_core::element::MAX_NAME)
            .collect(),
        description: member
            .description
            .chars()
            .take(looptake_core::element::MAX_DESCRIPTION)
            .collect(),
        images: https(&member.image_url)
            .map(|url| ElementImage {
                url,
                view: View::Sheet,
                label: None,
            })
            .into_iter()
            .collect(),
        voice: https(&member.voice).map(|sample_url| ElementVoice::Clone {
            sample_url,
            model: None,
        }),
        ..ElementBody::default()
    }
    .normalised(kind)
    .map_err(|error| DbError::InvalidRow {
        detail: error.message().to_owned(),
    })?;
    Ok(NewElement {
        id: ElementId::from_uuid(member.element),
        workspace_id: workspace,
        kind,
        handle,
        origin: Origin::Script,
        likeness: Likeness::Synthetic,
        body,
        note: "Cast by a production.".to_owned(),
    })
}

/// Save a member as an element with the first free handle, unless its id is in the library
/// already.
///
/// # Errors
///
/// [`DbError::InvalidRow`] for a member that is not a valid element; otherwise the database's.
pub async fn add_member(
    scope: &mut TeamScope<'_>,
    workspace: WorkspaceId,
    member: &CastMember,
) -> Result<()> {
    match crate::elements::fetch(scope, ElementId::from_uuid(member.element)).await {
        Ok(_) => return Ok(()),
        Err(DbError::NotFound) => {}
        Err(other) => return Err(other),
    }
    let candidates = handle_candidates(member);
    let taken: Vec<String> = crate::elements::by_handles(scope, workspace, &candidates)
        .await?
        .into_iter()
        .map(|row| row.handle.as_str().to_owned())
        .collect();
    let handle = candidates
        .iter()
        .find(|candidate| !taken.contains(candidate))
        .and_then(|free| Handle::parse(free).ok())
        .ok_or_else(|| DbError::Conflict {
            constraint: "elements_handle_unique".to_owned(),
        })?;
    crate::elements::create(scope, &element_of(workspace, member, handle)?).await?;
    Ok(())
}

/// The Elements with these ids, in that order. An id this workspace does not have is left out.
///
/// # Errors
///
/// The database's.
pub async fn elements(
    scope: &mut TeamScope<'_>,
    workspace: WorkspaceId,
    ids: &[Uuid],
) -> Result<Vec<CastMember>> {
    let mut found = Vec::with_capacity(ids.len());
    for id in ids {
        match crate::elements::fetch(scope, ElementId::from_uuid(*id)).await {
            Ok(element) if element.workspace_id == workspace => found.push(member_of(&element)),
            Ok(_) | Err(DbError::NotFound) => {}
            Err(other) => return Err(other),
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIGRATION: &str = include_str!("../migrations/0140_productions.sql");

    #[test]
    fn the_tables_are_tenant_isolated_granted_and_bounded() {
        for line in [
            "select looptake_enable_tenant_rls('productions');",
            "select looptake_enable_tenant_rls('series');",
            "grant select, insert, update, delete on productions to looptake_app;",
            "grant select, insert, update, delete on series to looptake_app;",
            "productions_workspace_idx on productions (workspace_id, updated_at desc, id desc)",
        ] {
            assert!(MIGRATION.contains(line), "{line}");
        }
        for status in ProductionStatus::ALL {
            assert!(MIGRATION.contains(&format!("'{}'", status.as_str())));
        }
        assert!(
            MIGRATION
                .trim_end()
                .ends_with("select looptake_assert_rls_complete();")
        );
    }

    #[test]
    fn the_statements_bind_what_they_name() {
        let source = include_str!("productions.rs");
        for (name, sql) in [
            ("INSERT_PRODUCTION", INSERT_PRODUCTION),
            ("SAVE_PRODUCTION", SAVE_PRODUCTION),
            ("SELECT_PRODUCTIONS", SELECT_PRODUCTIONS),
            ("INSERT_SERIES", INSERT_SERIES),
            ("SAVE_SERIES", SAVE_SERIES),
        ] {
            crate::bind_audit::assert_agree(source, name, sql);
        }
    }
}
