//! Elements against a real Postgres, under the application role: today's Lab references moved by
//! `0155` without loss, versions written once and pinned, a stale edit refused, one handle per
//! workspace, a real person's consent moving with its record, and another team that sees nothing.
//!
//! Owns a fresh database, so `0155` runs over references written before it. Skipped unless
//! `LOOPTAKE_TEST_DATABASE_URL` names a server where the role may create databases.

use std::borrow::Cow;
use std::sync::Arc;

use looptake_api::store::{
    CatalogStore as _, ElementCreation, ElementEdit, ElementStore as _, IdentityStore as _,
    NewVersion,
};
use looptake_core::element::{ElementBody, ElementImage, ElementKind, ElementVoice, Handle, View};
use looptake_core::{
    ArtefactKind, ConsentAction, ConsentStatus, ElementId, FixedClock, SeededEntropy, SubjectKind,
    TeamId, UserId, WorkspaceId,
};
use looptake_db::elements::{ElementQuery, Likeness, NewElement, Origin};
use looptake_db::influencers::consent::{ConsentTarget, NewConsentRecord};
use looptake_db::{Db, DbError, PoolConfig};
use uuid::Uuid;

const ENV_URL: &str = "LOOPTAKE_TEST_DATABASE_URL";
const APP_ROLE: &str = "looptake_elements_test_app";
const APP_PASSWORD: &str = "elements-test-app";

/// The server URL with another database name.
fn with_database(url: &str, database: &str) -> String {
    let (base, _) = url.rsplit_once('/').unwrap_or((url, ""));
    format!("{base}/{database}")
}

fn app_url(owner: &str) -> String {
    let (_, rest) = owner.split_once("://").unwrap_or(("postgres", owner));
    let host = rest.split_once('@').map_or(rest, |(_, host)| host);
    format!("postgres://{APP_ROLE}:{APP_PASSWORD}@{host}")
}

fn at(raw: &str) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::parse_from_rfc3339(raw)
        .unwrap_or_else(|error| panic!("{raw} is not an instant: {error}"))
        .with_timezone(&chrono::Utc)
}

async fn tenant(
    store: &looptake_api::store::PgStore,
    entropy: &SeededEntropy,
    tag: &str,
) -> (TeamId, WorkspaceId) {
    let workspace = WorkspaceId::generate(entropy);
    let team = TeamId::generate(entropy);
    store
        .create_tenant(looptake_api::store::NewTenant {
            user: looptake_db::users::NewUser {
                id: UserId::generate(entropy),
                email: format!("elements-{tag}@cast.test"),
                password_hash: "x".to_owned(),
                display_name: None,
            },
            team_id: team,
            team_name: format!("cast {tag}"),
            team_slug: format!("cast-{tag}"),
            membership_id: looptake_core::uuid_v4(entropy),
            workspace: Some(looptake_db::workspaces::NewWorkspace {
                id: workspace,
                name: "Cast".to_owned(),
                slug: format!("cast-{tag}"),
                website_url: None,
                timezone: "UTC".to_owned(),
                is_default: true,
            }),
        })
        .await
        .unwrap_or_else(|error| panic!("tenant: {error:?}"));
    (team, workspace)
}

/// One Lab reference, written as the API wrote them before `0155`.
async fn reference(
    owner: &Db,
    team: TeamId,
    workspace: WorkspaceId,
    kind: &str,
    label: &str,
    media: (Option<&str>, Option<&str>),
) -> Uuid {
    let id = Uuid::new_v4();
    let mut tx = owner.pool().begin().await.expect("a transaction");
    sqlx::query(looptake_db::pool::SET_LOCAL_SQL)
        .bind(looptake_db::pool::TEAM_SETTING)
        .bind(team.as_uuid().to_string())
        .execute(&mut *tx)
        .await
        .expect("scoped");
    sqlx::query(
        "insert into lab_references (id, team_id, workspace_id, kind, label, description, \
         image_url, audio_url) values ($1, $2, $3, $4, $5, 'As it was.', $6, $7)",
    )
    .bind(id)
    .bind(team.as_uuid())
    .bind(workspace.as_uuid())
    .bind(kind)
    .bind(label)
    .bind(media.0)
    .bind(media.1)
    .execute(&mut *tx)
    .await
    .unwrap_or_else(|error| panic!("a reference: {error:?}"));
    tx.commit().await.expect("commit");
    id
}

fn element(
    workspace: WorkspaceId,
    kind: ElementKind,
    handle: &str,
    likeness: Likeness,
) -> NewElement {
    NewElement {
        id: ElementId::from_uuid(Uuid::new_v4()),
        workspace_id: workspace,
        kind,
        handle: Handle::parse(handle).expect("a handle"),
        origin: Origin::Manual,
        likeness,
        body: ElementBody {
            name: handle.to_owned(),
            description: "Version one.".to_owned(),
            images: vec![ElementImage {
                url: format!("https://cdn.looptake.test/{handle}.png"),
                view: View::Front,
                label: None,
            }],
            ..ElementBody::default()
        },
        note: String::new(),
    }
}

#[tokio::test]
async fn references_move_into_elements_and_versions_hold() {
    let Ok(server) = std::env::var(ENV_URL) else {
        eprintln!("{ENV_URL} is not set; skipping");
        return;
    };
    let admin = Db::connect_unchecked(&PoolConfig::new(&server))
        .await
        .expect("the server connects");
    let database = format!(
        "looptake_elements_{}",
        &Uuid::new_v4().simple().to_string()[..8]
    );
    sqlx::query(sqlx::AssertSqlSafe(format!("create database {database}")))
        .execute(admin.pool())
        .await
        .expect("a fresh database");
    let owner_url = with_database(&server, &database);
    let owner = Db::connect_unchecked(&PoolConfig::new(&owner_url))
        .await
        .expect("the owner connects");

    // Every migration before `0155`, so references exist to be moved.
    let before = sqlx::migrate::Migrator {
        migrations: Cow::Owned(
            looptake_db::MIGRATOR
                .migrations
                .iter()
                .filter(|migration| migration.version < 155)
                .cloned()
                .collect(),
        ),
        ignore_missing: true,
        ..sqlx::migrate::Migrator::DEFAULT
    };
    before
        .run(owner.pool())
        .await
        .expect("migrations up to 0154");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "do $$ begin
            if not exists (select 1 from pg_roles where rolname = '{APP_ROLE}') then
                create role {APP_ROLE} login password '{APP_PASSWORD}' in role looptake_app;
            end if;
         end $$"
    )))
    .execute(owner.pool())
    .await
    .expect("app role");
    let db = Db::connect(&PoolConfig::new(with_database(
        &app_url(&server),
        &database,
    )))
    .await
    .expect("the app role connects");
    let clock = Arc::new(FixedClock::new(at("2026-12-13T09:00:00Z")));
    let entropy =
        SeededEntropy::for_tests(u64::try_from(Uuid::new_v4().as_u128() >> 64).unwrap_or(7));
    let store = looptake_api::store::PgStore::new(db.clone(), clock as _);
    let (team, workspace) = tenant(&store, &entropy, "a").await;
    let (stranger, elsewhere) = tenant(&store, &entropy, "b").await;

    let mara = reference(
        &owner,
        team,
        workspace,
        "character",
        "Mara",
        (Some("https://cdn.looptake.test/mara.png"), None),
    )
    .await;
    let set = reference(
        &owner,
        team,
        workspace,
        "set",
        "A",
        (Some("https://cdn.looptake.test/set.png"), None),
    )
    .await;
    let voice = reference(
        &owner,
        team,
        workspace,
        "voice",
        "mara",
        (None, Some("https://cdn.looptake.test/mara.mp3")),
    )
    .await;
    let mug = reference(
        &owner,
        team,
        workspace,
        "prop",
        "Red mug!",
        (Some("https://cdn.looptake.test/mug.png"), None),
    )
    .await;

    owner.migrate().await.expect("0155 and after");

    // Every reference is an element with its id, a handle from its label, and its media.
    let moved = store
        .list_elements(team, workspace, ElementQuery::default())
        .await
        .expect("the cast");
    assert_eq!(moved.len(), 4);
    let find = |id: Uuid| {
        moved
            .iter()
            .find(|row| row.id.as_uuid() == id)
            .unwrap_or_else(|| panic!("{id} was lost"))
    };
    assert_eq!(
        (find(mara).handle.as_str(), find(mara).kind),
        ("mara", ElementKind::Character)
    );
    assert_eq!(
        (find(set).handle.as_str(), find(set).kind),
        ("location_a", ElementKind::Location)
    );
    assert_eq!(find(voice).handle.as_str(), "mara_2", "a clash is numbered");
    assert_eq!(find(mug).handle.as_str(), "red_mug");
    assert_eq!(find(mara).version.body.images[0].view, View::Sheet);
    assert_eq!(find(mara).version.body.description, "As it was.");
    assert_eq!(
        find(voice).version.body.voice,
        Some(ElementVoice::Clone {
            sample_url: "https://cdn.looptake.test/mara.mp3".to_owned(),
            model: None
        })
    );
    assert!(moved.iter().all(|row| row.origin == Origin::Reference));
    assert!(moved.iter().all(|row| row.likeness == Likeness::Unrecorded));

    // Another team sees none of them, and cannot reach one by id.
    assert!(
        store
            .list_elements(stranger, elsewhere, ElementQuery::default())
            .await
            .expect("a list")
            .is_empty()
    );
    assert!(matches!(
        store.element(stranger, find(mara).id).await,
        Err(DbError::NotFound)
    ));

    // A new element; an edit is version 2 and version 1 is unchanged.
    let kitchen = element(
        workspace,
        ElementKind::Location,
        "kitchen",
        Likeness::Synthetic,
    );
    let id = kitchen.id;
    store
        .create_element(
            team,
            ElementCreation {
                element: kitchen,
                consent: None,
                audit: None,
            },
        )
        .await
        .expect("an element");
    let next = |description: &str, based_on: Option<i32>| {
        ElementEdit::Version(NewVersion {
            body: ElementBody {
                name: "kitchen".to_owned(),
                description: description.to_owned(),
                ..ElementBody::default()
            },
            note: "An edit.".to_owned(),
            based_on,
        })
    };
    let two = store
        .edit_element(team, id, next("Version two.", Some(1)))
        .await
        .expect("version 2");
    assert_eq!((two.current_version, two.version.version), (2, 2));
    assert!(matches!(
        store.edit_element(team, id, next("Stale.", Some(1))).await,
        Err(DbError::Conflict { .. })
    ));
    let pinned = store.element_version(team, id, 1).await.expect("version 1");
    assert_eq!(pinned.body.description, "Version one.");
    assert_eq!(
        store
            .element_versions(team, id)
            .await
            .expect("history")
            .len(),
        2
    );

    // One handle per workspace; the same handle in another workspace is fine.
    let taken = store
        .create_element(
            team,
            ElementCreation {
                element: element(workspace, ElementKind::Prop, "kitchen", Likeness::Synthetic),
                consent: None,
                audit: None,
            },
        )
        .await;
    assert!(matches!(taken, Err(DbError::Conflict { .. })), "{taken:?}");
    store
        .create_element(
            stranger,
            ElementCreation {
                element: element(elsewhere, ElementKind::Prop, "kitchen", Likeness::Synthetic),
                consent: None,
                audit: None,
            },
        )
        .await
        .expect("another workspace's kitchen");
    let renamed = store
        .edit_element(
            team,
            id,
            ElementEdit::Handle(Handle::parse("galley").expect("handle")),
        )
        .await
        .expect("renamed");
    assert_eq!(
        (renamed.handle.as_str(), renamed.current_version),
        ("galley", 2)
    );

    // A real person's element: consent lands with it, and a withdrawal moves its status.
    let person = element(
        workspace,
        ElementKind::Character,
        "ada",
        Likeness::RealPerson(ConsentStatus::Attested),
    );
    let ada = person.id;
    let record = |action: ConsentAction, artefact: bool| NewConsentRecord {
        id: Uuid::new_v4(),
        workspace_id: workspace,
        target: ConsentTarget::Element(ada),
        action,
        subject_kind: SubjectKind::RealPerson,
        subject_name: Some("Ada".to_owned()),
        statement: "A signed release.".to_owned(),
        artefact_key: artefact.then(|| "invoice/a/b/consent/c/release.pdf".to_owned()),
        artefact_kind: artefact.then_some(ArtefactKind::WrittenRelease),
        artefact_bytes: artefact.then_some(1_024),
        artefact_sha256: artefact.then(|| "ab".repeat(32)),
        actor_type: looptake_db::ActorType::System,
        actor_id: None,
        actor_label: None,
        ip_address: None,
        user_agent: None,
    };
    store
        .create_element(
            team,
            ElementCreation {
                element: person,
                consent: Some(record(ConsentAction::Attest, true)),
                audit: None,
            },
        )
        .await
        .expect("a likeness with its release");
    let audit = looptake_db::audit::NewAuditEntry {
        id: Uuid::new_v4(),
        workspace_id: Some(workspace),
        actor_type: looptake_db::ActorType::System,
        actor_id: None,
        actor_label: None,
        action: ConsentAction::Withdraw.element_audit_action().to_owned(),
        target_type: Some("element".to_owned()),
        target_id: Some(ada.as_uuid()),
        metadata: serde_json::json!({}),
        ip_address: None,
        user_agent: None,
    };
    store
        .record_consent(team, record(ConsentAction::Withdraw, false), audit)
        .await
        .expect("a withdrawal");
    let withdrawn = store.element(team, ada).await.expect("ada");
    assert_eq!(
        withdrawn.likeness,
        Likeness::RealPerson(ConsentStatus::Withdrawn)
    );
    assert_eq!(
        store
            .consent_history(team, ConsentTarget::Element(ada))
            .await
            .expect("history")
            .len(),
        2
    );

    // Deleting takes every version with it.
    assert!(store.delete_element(team, id).await.expect("deleted"));
    assert!(matches!(
        store.element_version(team, id, 1).await,
        Err(DbError::NotFound)
    ));

    drop(db);
    drop(owner);
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "drop database {database} with (force)"
    )))
    .execute(admin.pool())
    .await
    .expect("the database is dropped");
}
