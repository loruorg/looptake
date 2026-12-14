//! Apply the migrations as the schema owner, then make the app's login role when it is missing.
//!
//! Not part of the API's boot: the app role has no DDL (a role that can `ALTER TABLE` can disable
//! row-level security), so the owner's URL is separate from the app's. Replicas started at once
//! wait on the migration lock.

use looptake_db::{Db, LoginRole, PoolConfig};

/// The owner's connection string. Separate from `DATABASE_URL` so that a deployment cannot
/// migrate with the application role by accident.
const ENV_MIGRATE_URL: &str = "LOOPTAKE_MIGRATE_DATABASE_URL";
/// The app's connection string. The owner makes its role when the role does not exist.
const ENV_DATABASE_URL: &str = "DATABASE_URL";

pub(crate) async fn run() -> Result<(), String> {
    let read = |name: &str| {
        std::env::var(name)
            .ok()
            .filter(|value| !value.trim().is_empty())
    };
    let app_url = read(ENV_DATABASE_URL);
    // `DATABASE_URL` alone is for local development, where one role does everything.
    let Some(owner_url) = read(ENV_MIGRATE_URL).or_else(|| app_url.clone()) else {
        return Err(format!(
            "set {ENV_MIGRATE_URL} (or {ENV_DATABASE_URL}) to the schema owner's connection string"
        ));
    };

    // `connect_unchecked`: `Db::connect` refuses the owner, which is the role this must be.
    let config = PoolConfig::new(owner_url)
        .with_application_name("looptake-migrate")
        .with_max_connections(1)
        .with_min_connections(1);
    let db = Db::connect_unchecked(&config)
        .await
        .map_err(|error| format!("could not connect as the schema owner: {error}"))?;
    db.migrate()
        .await
        .map_err(|error| format!("migration failed: {error}"))?;
    tracing::info!("migrations applied");

    let Some(app_url) = app_url else {
        return Ok(());
    };
    match db.ensure_login_role(&app_url).await {
        Ok(LoginRole::Created(role)) => tracing::info!(%role, "made the app's login role"),
        Ok(LoginRole::Exists(_) | LoginRole::IsOwner(_)) => {}
        Err(error) => return Err(format!("could not make the app's login role: {error}")),
    }
    Ok(())
}
