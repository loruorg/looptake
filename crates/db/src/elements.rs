//! Elements and their versions. See `0155_elements.sql` and `0156_element_consent.sql`.
//!
//! An element row holds what does not change between versions: kind, handle, origin and consent.
//! Each version is written once; an edit inserts the next and moves `current_version` in the same
//! transaction, under the element's row lock.

use chrono::{DateTime, Utc};
use looptake_core::element::{ElementBody, ElementKind, ElementVoice, Handle};
use looptake_core::{ConsentStatus, ElementId, SubjectKind, WorkspaceId};

use crate::error::{DbError, Result};
use crate::pool::TeamScope;
use crate::row::RowExt as _;

/// How an element was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Origin {
    Manual,
    Builder,
    Photos,
    Prompt,
    Script,
    Product,
    Starter,
    /// Moved from the Lab's references by `0155`.
    Reference,
}

impl Origin {
    pub const ALL: [Self; 8] = [
        Self::Manual,
        Self::Builder,
        Self::Photos,
        Self::Prompt,
        Self::Script,
        Self::Product,
        Self::Starter,
        Self::Reference,
    ];

    /// The wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Builder => "builder",
            Self::Photos => "photos",
            Self::Prompt => "prompt",
            Self::Script => "script",
            Self::Product => "product",
            Self::Starter => "starter",
            Self::Reference => "reference",
        }
    }
}

impl std::str::FromStr for Origin {
    type Err = DbError;

    fn from_str(s: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|origin| origin.as_str() == s)
            .ok_or_else(|| DbError::Decode {
                column: "origin",
                detail: format!("`{s}` is not an element origin"),
            })
    }
}

/// What an element's pictures are of. A moved reference predates the question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Likeness {
    /// An invented character, or a thing: nobody to consent.
    Synthetic,
    /// A real person, and where their consent stands.
    RealPerson(ConsentStatus),
    /// A reference moved by `0155`: never asked. Renders as before.
    Unrecorded,
}

impl Likeness {
    /// The subject column.
    #[must_use]
    pub const fn subject(self) -> Option<SubjectKind> {
        match self {
            Self::Synthetic => Some(SubjectKind::Synthetic),
            Self::RealPerson(_) => Some(SubjectKind::RealPerson),
            Self::Unrecorded => None,
        }
    }

    /// The consent column, which every render path reads.
    #[must_use]
    pub const fn consent(self) -> Option<ConsentStatus> {
        match self {
            Self::Synthetic => Some(ConsentStatus::NotRequired),
            Self::RealPerson(status) => Some(status),
            Self::Unrecorded => None,
        }
    }

    fn from_columns(subject: Option<SubjectKind>, consent: Option<ConsentStatus>) -> Result<Self> {
        match (subject, consent) {
            (Some(SubjectKind::Synthetic), _) => Ok(Self::Synthetic),
            (Some(SubjectKind::RealPerson), Some(status)) => Ok(Self::RealPerson(status)),
            (None, None) => Ok(Self::Unrecorded),
            _ => Err(DbError::Decode {
                column: "consent_status",
                detail: "a real person's element has no consent status".to_owned(),
            }),
        }
    }
}

/// One version's content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElementVersion {
    pub version: i32,
    pub body: ElementBody,
    pub note: String,
    pub created_at: DateTime<Utc>,
}

/// An element at one of its versions: the current one unless a pin chose another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Element {
    pub id: ElementId,
    pub workspace_id: WorkspaceId,
    pub kind: ElementKind,
    pub handle: Handle,
    pub current_version: i32,
    pub origin: Origin,
    pub likeness: Likeness,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub version: ElementVersion,
}

/// What creating an element writes: the element and its version 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewElement {
    pub id: ElementId,
    pub workspace_id: WorkspaceId,
    pub kind: ElementKind,
    pub handle: Handle,
    pub origin: Origin,
    /// `Synthetic` or `RealPerson(Attested)`: a new likeness of a real person starts attested,
    /// with its record written in the same transaction.
    pub likeness: Likeness,
    pub body: ElementBody,
    pub note: String,
}

impl NewElement {
    /// The row this would read back as, for the memory store.
    #[must_use]
    pub fn row(&self, now: DateTime<Utc>) -> Element {
        Element {
            id: self.id,
            workspace_id: self.workspace_id,
            kind: self.kind,
            handle: self.handle.clone(),
            current_version: 1,
            origin: self.origin,
            likeness: self.likeness,
            created_at: now,
            updated_at: now,
            version: ElementVersion {
                version: 1,
                body: self.body.clone(),
                note: self.note.clone(),
                created_at: now,
            },
        }
    }
}

/// What a list asks for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ElementQuery {
    pub kind: Option<ElementKind>,
    /// Matched against handle, name, description and tags, case-insensitively.
    pub search: Option<String>,
}

impl ElementQuery {
    /// Whether an element passes the filters. The memory store and tests share it.
    #[must_use]
    pub fn matches(&self, element: &Element) -> bool {
        if self.kind.is_some_and(|kind| kind != element.kind) {
            return false;
        }
        let Some(needle) = self.search.as_deref().map(str::to_lowercase) else {
            return true;
        };
        let body = &element.version.body;
        element.handle.as_str().contains(&needle)
            || body.name.to_lowercase().contains(&needle)
            || body.description.to_lowercase().contains(&needle)
            || body.tags.iter().any(|tag| tag.contains(&needle))
    }
}

/// The most elements one list returns.
pub const MAX_LIST: i64 = 500;

/// The element and its version joined: every read selects this, then filters.
macro_rules! select_elements {
    ($filter:literal) => {
        concat!(
            "select e.id, e.workspace_id, e.kind, e.handle, e.current_version, e.origin, \
             e.subject_kind, e.consent_status, e.created_at, e.updated_at, v.version, v.name, \
             v.description, v.persona, v.tags, v.images, v.voice, v.palette, v.note, \
             v.created_at as version_created_at from elements e join element_versions v \
             on v.element_id = e.id and v.version = e.current_version ",
            $filter
        )
    };
}

const SELECT_ONE: &str = select_elements!("where e.id = $1");

const SELECT_LIST: &str = select_elements!(
    "where e.workspace_id = $1 and ($2::text is null or e.kind = $2) and ($3::text is null \
     or e.handle like $3 or lower(v.name) like $3 or lower(v.description) like $3 \
     or lower(v.tags::text) like $3) order by e.created_at desc, e.id desc limit $4"
);

const SELECT_BY_HANDLES: &str =
    select_elements!("where e.workspace_id = $1 and e.handle = any($2)");

const INSERT_ELEMENT: &str = "insert into elements (id, team_id, workspace_id, kind, handle, \
     current_version, origin, subject_kind, consent_status) \
     values ($1, $2, $3, $4, $5, 1, $6, $7, $8)";

const INSERT_VERSION: &str = "insert into element_versions (team_id, element_id, version, name, \
     description, persona, tags, images, voice, palette, note) \
     values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)";

const LOCK_ELEMENT: &str = "select current_version from elements where id = $1 for update";

const MOVE_CURRENT: &str =
    "update elements set current_version = $2, updated_at = now() where id = $1";

const SET_HANDLE: &str = "update elements set handle = $2, updated_at = now() where id = $1";

const SET_CONSENT: &str = "update elements set consent_status = $2 where id = $1 and subject_kind = 'real_person' \
     returning id";

const DELETE_ELEMENT: &str = "delete from elements where id = $1";

const SELECT_VERSIONS: &str = "select version, name, description, persona, tags, images, voice, \
     palette, note, created_at as version_created_at from element_versions \
     where element_id = $1 order by version desc";

const SELECT_VERSION: &str = "select version, name, description, persona, tags, images, voice, \
     palette, note, created_at as version_created_at from element_versions \
     where element_id = $1 and version = $2";

fn map_version(row: &sqlx::postgres::PgRow) -> Result<ElementVersion> {
    Ok(ElementVersion {
        version: row.col("version")?,
        body: ElementBody {
            name: row.col("name")?,
            description: row.col("description")?,
            persona: row.col("persona")?,
            tags: row.json("tags")?,
            images: row.json("images")?,
            voice: row.opt_json::<ElementVoice>("voice")?,
            palette: row.json("palette")?,
        },
        note: row.col("note")?,
        created_at: row.col("version_created_at")?,
    })
}

fn map(row: &sqlx::postgres::PgRow) -> Result<Element> {
    let handle: String = row.col("handle")?;
    Ok(Element {
        id: row.id("id")?,
        workspace_id: row.id("workspace_id")?,
        kind: row.wire("kind")?,
        handle: Handle::parse(&handle).map_err(|_| DbError::Decode {
            column: "handle",
            detail: format!("`{handle}` is not a handle"),
        })?,
        current_version: row.col("current_version")?,
        origin: row.wire("origin")?,
        likeness: Likeness::from_columns(
            row.opt_wire("subject_kind")?,
            row.opt_wire("consent_status")?,
        )?,
        created_at: row.col("created_at")?,
        updated_at: row.col("updated_at")?,
        version: map_version(row)?,
    })
}

fn json(value: &impl serde::Serialize) -> Result<serde_json::Value> {
    serde_json::to_value(value).map_err(|error| DbError::InvalidRow {
        detail: format!("an element field did not serialise: {error}"),
    })
}

async fn insert_version(
    scope: &mut TeamScope<'_>,
    id: ElementId,
    version: i32,
    body: &ElementBody,
    note: &str,
) -> Result<()> {
    let voice = body.voice.as_ref().map(json).transpose()?;
    sqlx::query(INSERT_VERSION)
        .bind(scope.team().as_uuid())
        .bind(id.as_uuid())
        .bind(version)
        .bind(&body.name)
        .bind(&body.description)
        .bind(&body.persona)
        .bind(json(&body.tags)?)
        .bind(json(&body.images)?)
        .bind(voice)
        .bind(json(&body.palette)?)
        .bind(note)
        .execute(scope.conn())
        .await?;
    Ok(())
}

/// Create an element and its version 1.
///
/// # Errors
///
/// [`DbError::Conflict`] on `elements_handle_unique` when the workspace has the handle already.
pub async fn create(scope: &mut TeamScope<'_>, new: &NewElement) -> Result<Element> {
    sqlx::query(INSERT_ELEMENT)
        .bind(new.id.as_uuid())
        .bind(scope.team().as_uuid())
        .bind(new.workspace_id.as_uuid())
        .bind(new.kind.as_str())
        .bind(new.handle.as_str())
        .bind(new.origin.as_str())
        .bind(new.likeness.subject().map(SubjectKind::as_str))
        .bind(new.likeness.consent().map(ConsentStatus::as_str))
        .execute(scope.conn())
        .await?;
    insert_version(scope, new.id, 1, &new.body, &new.note).await?;
    fetch(scope, new.id).await
}

/// One element at its current version.
///
/// # Errors
///
/// [`DbError::NotFound`] when this tenant has no such element.
pub async fn fetch(scope: &mut TeamScope<'_>, id: ElementId) -> Result<Element> {
    let row = sqlx::query(SELECT_ONE)
        .bind(id.as_uuid())
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map(&row)
}

/// A workspace's elements at their current versions, newest first.
///
/// # Errors
///
/// The database's.
pub async fn list(
    scope: &mut TeamScope<'_>,
    workspace: WorkspaceId,
    query: &ElementQuery,
) -> Result<Vec<Element>> {
    let search = query
        .search
        .as_deref()
        .map(|text| format!("%{}%", text.to_lowercase().replace(['%', '_', '\\'], "")));
    let rows = sqlx::query(SELECT_LIST)
        .bind(workspace.as_uuid())
        .bind(query.kind.map(ElementKind::as_str))
        .bind(search)
        .bind(MAX_LIST)
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(map).collect()
}

/// The elements of a workspace with these handles, at their current versions.
///
/// # Errors
///
/// The database's.
pub async fn by_handles(
    scope: &mut TeamScope<'_>,
    workspace: WorkspaceId,
    handles: &[String],
) -> Result<Vec<Element>> {
    if handles.is_empty() {
        return Ok(Vec::new());
    }
    let rows = sqlx::query(SELECT_BY_HANDLES)
        .bind(workspace.as_uuid())
        .bind(handles)
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(map).collect()
}

/// Every version of an element, newest first.
///
/// # Errors
///
/// The database's. An unknown element has no versions.
pub async fn versions(scope: &mut TeamScope<'_>, id: ElementId) -> Result<Vec<ElementVersion>> {
    let rows = sqlx::query(SELECT_VERSIONS)
        .bind(id.as_uuid())
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(map_version).collect()
}

/// One version of an element.
///
/// # Errors
///
/// [`DbError::NotFound`] when the element or the version does not exist.
pub async fn version(
    scope: &mut TeamScope<'_>,
    id: ElementId,
    version: i32,
) -> Result<ElementVersion> {
    let row = sqlx::query(SELECT_VERSION)
        .bind(id.as_uuid())
        .bind(version)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map_version(&row)
}

/// Write the next version and make it current.
///
/// `based_on`, when given, is the version the editor started from: a newer current version is a
/// conflict, so two editors cannot silently overwrite each other.
///
/// # Errors
///
/// [`DbError::NotFound`] for an unknown element; [`DbError::Conflict`] on
/// `element_versions_based_on` when `based_on` is not the current version.
pub async fn revise(
    scope: &mut TeamScope<'_>,
    id: ElementId,
    body: &ElementBody,
    note: &str,
    based_on: Option<i32>,
) -> Result<Element> {
    let current: i32 = sqlx::query_scalar(LOCK_ELEMENT)
        .bind(id.as_uuid())
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    if based_on.is_some_and(|based_on| based_on != current) {
        return Err(DbError::Conflict {
            constraint: "element_versions_based_on".to_owned(),
        });
    }
    let next = current + 1;
    insert_version(scope, id, next, body, note).await?;
    sqlx::query(MOVE_CURRENT)
        .bind(id.as_uuid())
        .bind(next)
        .execute(scope.conn())
        .await?;
    fetch(scope, id).await
}

/// Give an element a new handle.
///
/// # Errors
///
/// [`DbError::Conflict`] on `elements_handle_unique`; [`DbError::NotFound`].
pub async fn set_handle(scope: &mut TeamScope<'_>, id: ElementId, handle: &Handle) -> Result<()> {
    let done = sqlx::query(SET_HANDLE)
        .bind(id.as_uuid())
        .bind(handle.as_str())
        .execute(scope.conn())
        .await?;
    if done.rows_affected() == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

/// Move a real person's element to a consent status. Crate-private: every change goes through
/// [`crate::influencers::consent::record`], which writes the history in the same transaction.
pub(crate) async fn set_consent(
    scope: &mut TeamScope<'_>,
    id: ElementId,
    status: ConsentStatus,
) -> Result<()> {
    sqlx::query(SET_CONSENT)
        .bind(id.as_uuid())
        .bind(status.as_str())
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    Ok(())
}

/// Delete an element and every version. `false` when this tenant has no such element.
///
/// # Errors
///
/// The database's.
pub async fn delete(scope: &mut TeamScope<'_>, id: ElementId) -> Result<bool> {
    let done = sqlx::query(DELETE_ELEMENT)
        .bind(id.as_uuid())
        .execute(scope.conn())
        .await?;
    Ok(done.rows_affected() > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIGRATION: &str = include_str!("../migrations/0155_elements.sql");
    const CONSENT: &str = include_str!("../migrations/0156_element_consent.sql");

    #[test]
    fn the_checks_list_exactly_the_domain_values() {
        let kinds: Vec<String> = ElementKind::ALL
            .iter()
            .map(|kind| format!("'{}'", kind.as_str()))
            .collect();
        let squashed: String = MIGRATION.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            squashed.contains(&format!("kind in ({})", kinds.join(", "))),
            "kinds"
        );
        let origins: Vec<String> = Origin::ALL
            .iter()
            .map(|origin| format!("'{}'", origin.as_str()))
            .collect();
        assert!(
            squashed.contains(&format!("origin in ({})", origins.join(", "))),
            "origins"
        );
        for origin in Origin::ALL {
            assert_eq!(origin.as_str().parse::<Origin>().ok(), Some(origin));
        }
    }

    #[test]
    fn versions_are_history_and_every_table_is_tenant_scoped() {
        assert!(MIGRATION.contains("grant select, insert on element_versions to looptake_app"));
        assert!(!MIGRATION.contains("update, delete on element_versions"));
        for table in ["elements", "element_versions"] {
            assert!(MIGRATION.contains(&format!("looptake_enable_tenant_rls('{table}')")));
        }
        assert!(MIGRATION.contains("drop table lab_references"));
        assert!(CONSENT.contains("num_nonnulls(influencer_id, element_id) = 1"));
    }

    #[test]
    fn every_statement_binds_what_it_names() {
        let source = include_str!("elements.rs");
        for (name, sql) in [
            ("INSERT_ELEMENT", INSERT_ELEMENT),
            ("INSERT_VERSION", INSERT_VERSION),
            ("SELECT_LIST", SELECT_LIST),
            ("SELECT_BY_HANDLES", SELECT_BY_HANDLES),
            ("SELECT_VERSION", SELECT_VERSION),
            ("MOVE_CURRENT", MOVE_CURRENT),
            ("SET_HANDLE", SET_HANDLE),
            ("SET_CONSENT", SET_CONSENT),
        ] {
            crate::bind_audit::assert_agree(source, name, sql);
        }
    }

    #[test]
    fn the_handle_check_is_the_domain_rule() {
        assert!(MIGRATION.contains("'^[a-z][a-z0-9_]{1,31}$'"));
        assert_eq!(looptake_core::element::MIN_HANDLE, 2);
        assert_eq!(looptake_core::element::MAX_HANDLE, 32);
    }

    #[test]
    fn a_likeness_round_trips_through_its_columns() {
        for likeness in [
            Likeness::Synthetic,
            Likeness::RealPerson(ConsentStatus::Attested),
            Likeness::RealPerson(ConsentStatus::Withdrawn),
            Likeness::Unrecorded,
        ] {
            assert_eq!(
                Likeness::from_columns(likeness.subject(), likeness.consent()).ok(),
                Some(likeness)
            );
        }
        assert!(Likeness::from_columns(Some(SubjectKind::RealPerson), None).is_err());
    }
}
