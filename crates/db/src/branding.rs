//! A team's white-label branding.

use chrono::{DateTime, Utc};
use looptake_core::TeamId;

use crate::error::Result;
use crate::pool::TeamScope;
use crate::row::RowExt as _;

/// Branding as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamBranding {
    pub team_id: TeamId,
    pub enabled: bool,
    pub display_name: Option<String>,
    pub logo_url: Option<String>,
    pub accent_color: Option<String>,
    pub support_email: Option<String>,
    pub custom_subdomain: Option<String>,
    pub updated_at: DateTime<Utc>,
}

impl TeamBranding {
    /// Whether public pages and mail should carry this branding.
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.enabled
    }
}

/// What a save writes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BrandingFields {
    pub enabled: bool,
    pub display_name: Option<String>,
    pub logo_url: Option<String>,
    pub accent_color: Option<String>,
    pub support_email: Option<String>,
    pub custom_subdomain: Option<String>,
}

const SELECT_BRANDING: &str = "\
select team_id, enabled, display_name, logo_url, accent_color, support_email, custom_subdomain,
       updated_at
  from team_branding";

const UPSERT_BRANDING: &str = "\
insert into team_branding (team_id, enabled, display_name, logo_url, accent_color, support_email,
                           custom_subdomain)
values ($1, $2, $3, $4, $5, $6, $7)
on conflict (team_id) do update set enabled = excluded.enabled,
    display_name = excluded.display_name, logo_url = excluded.logo_url,
    accent_color = excluded.accent_color, support_email = excluded.support_email,
    custom_subdomain = excluded.custom_subdomain
returning team_id, enabled, display_name, logo_url, accent_color, support_email,
          custom_subdomain, updated_at";

fn map(row: &sqlx::postgres::PgRow) -> Result<TeamBranding> {
    Ok(TeamBranding {
        team_id: row.id("team_id")?,
        enabled: row.col("enabled")?,
        display_name: row.col("display_name")?,
        logo_url: row.col("logo_url")?,
        accent_color: row.col("accent_color")?,
        support_email: row.col("support_email")?,
        custom_subdomain: row.col("custom_subdomain")?,
        updated_at: row.col("updated_at")?,
    })
}

/// The scoped team's branding, if it has saved any.
pub async fn find(scope: &mut TeamScope<'_>) -> Result<Option<TeamBranding>> {
    let row = sqlx::query(SELECT_BRANDING)
        .fetch_optional(scope.conn())
        .await?;
    row.as_ref().map(map).transpose()
}

/// Create or replace the scoped team's branding.
pub async fn upsert(scope: &mut TeamScope<'_>, fields: &BrandingFields) -> Result<TeamBranding> {
    let row = sqlx::query(UPSERT_BRANDING)
        .bind(scope.team().as_uuid())
        .bind(fields.enabled)
        .bind(fields.display_name.as_deref())
        .bind(fields.logo_url.as_deref())
        .bind(fields.accent_color.as_deref())
        .bind(fields.support_email.as_deref())
        .bind(fields.custom_subdomain.as_deref())
        .fetch_one(scope.conn())
        .await?;
    map(&row)
}
