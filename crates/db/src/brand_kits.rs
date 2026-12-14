//! Per-workspace brand kits.

use chrono::{DateTime, Utc};
use looptake_core::{AssetId, CaptionPlacement, CaptionStyle, FontFamily, TeamId, WorkspaceId};

use crate::error::{DbError, Result};
use crate::pool::TeamScope;
use crate::row::RowExt as _;

/// A kit as stored. The logo is an asset id; resolving it to a media source is the caller's job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredBrandKit {
    pub workspace_id: WorkspaceId,
    pub team_id: TeamId,
    pub logo_asset_id: Option<AssetId>,
    pub primary_color: Option<String>,
    pub secondary_color: Option<String>,
    pub text_color: Option<String>,
    pub font: FontFamily,
    pub caption_preset: CaptionStyle,
    pub caption_fill: Option<String>,
    pub caption_stroke: Option<String>,
    pub caption_highlight: Option<String>,
    pub caption_position: CaptionPlacement,
    pub voice_id: Option<String>,
    pub outro_text: Option<String>,
    pub outro_logo: bool,
    pub watermark: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl StoredBrandKit {
    /// The render-time kit. `logo` is the logo asset as a media source; `name` is drawn as the
    /// watermark when there is no logo.
    #[must_use]
    pub fn to_kit(&self, logo: Option<String>, name: &str) -> looptake_core::BrandKit {
        looptake_core::BrandKit {
            logo,
            primary_color: self.primary_color.clone(),
            secondary_color: self.secondary_color.clone(),
            text_color: self.text_color.clone(),
            font: self.font,
            captions: looptake_core::CaptionKit {
                preset: self.caption_preset,
                fill: self.caption_fill.clone(),
                stroke: self.caption_stroke.clone(),
                highlight: self.caption_highlight.clone(),
                placement: self.caption_position,
            },
            voice_id: self.voice_id.clone(),
            outro: self
                .outro_text
                .as_ref()
                .map(|text| looptake_core::OutroKit {
                    text: text.clone(),
                    logo: self.outro_logo,
                }),
            watermark: self.watermark,
            watermark_text: name
                .chars()
                .take(looptake_core::brand_kit::MAX_KIT_TEXT)
                .collect(),
        }
    }
}

/// What a save writes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BrandKitFields {
    pub logo_asset_id: Option<AssetId>,
    pub primary_color: Option<String>,
    pub secondary_color: Option<String>,
    pub text_color: Option<String>,
    pub font: FontFamily,
    pub caption_preset: CaptionStyle,
    pub caption_fill: Option<String>,
    pub caption_stroke: Option<String>,
    pub caption_highlight: Option<String>,
    pub caption_position: CaptionPlacement,
    pub voice_id: Option<String>,
    pub outro_text: Option<String>,
    pub outro_logo: bool,
    pub watermark: bool,
}

const SELECT_KIT: &str = "\
select workspace_id, team_id, logo_asset_id, primary_color, secondary_color, text_color, font,
       caption_preset, caption_fill, caption_stroke, caption_highlight, caption_position,
       voice_id, outro_text, outro_logo, watermark, created_at, updated_at
  from brand_kits
 where workspace_id = $1";

const UPSERT_KIT: &str = "\
insert into brand_kits (workspace_id, team_id, logo_asset_id, primary_color, secondary_color,
                        text_color, font, caption_preset, caption_fill, caption_stroke,
                        caption_highlight, caption_position, voice_id, outro_text, outro_logo,
                        watermark)
values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16)
on conflict (workspace_id) do update set logo_asset_id = excluded.logo_asset_id,
    primary_color = excluded.primary_color, secondary_color = excluded.secondary_color,
    text_color = excluded.text_color, font = excluded.font,
    caption_preset = excluded.caption_preset, caption_fill = excluded.caption_fill,
    caption_stroke = excluded.caption_stroke, caption_highlight = excluded.caption_highlight,
    caption_position = excluded.caption_position, voice_id = excluded.voice_id,
    outro_text = excluded.outro_text, outro_logo = excluded.outro_logo,
    watermark = excluded.watermark
returning workspace_id, team_id, logo_asset_id, primary_color, secondary_color, text_color, font,
          caption_preset, caption_fill, caption_stroke, caption_highlight, caption_position,
          voice_id, outro_text, outro_logo, watermark, created_at, updated_at";

/// The wire name of a font role.
#[must_use]
pub const fn font_str(font: FontFamily) -> &'static str {
    match font {
        FontFamily::Display => "display",
        FontFamily::Body => "body",
        FontFamily::Mono => "mono",
    }
}

/// Parse a font role.
#[must_use]
pub fn parse_font(value: &str) -> Option<FontFamily> {
    [FontFamily::Display, FontFamily::Body, FontFamily::Mono]
        .into_iter()
        .find(|font| font_str(*font) == value)
}

/// The wire name of a caption preset.
#[must_use]
pub const fn preset_str(style: CaptionStyle) -> &'static str {
    match style {
        CaptionStyle::Karaoke => "karaoke",
        CaptionStyle::Block => "block",
    }
}

/// Parse a caption preset.
#[must_use]
pub fn parse_preset(value: &str) -> Option<CaptionStyle> {
    [CaptionStyle::Karaoke, CaptionStyle::Block]
        .into_iter()
        .find(|style| preset_str(*style) == value)
}

fn decode<T>(column: &'static str, value: &str, parse: impl Fn(&str) -> Option<T>) -> Result<T> {
    parse(value).ok_or_else(|| DbError::InvalidRow {
        detail: format!("brand_kits.{column} holds `{value}`"),
    })
}

fn map(row: &sqlx::postgres::PgRow) -> Result<StoredBrandKit> {
    let font: String = row.col("font")?;
    let preset: String = row.col("caption_preset")?;
    let position: String = row.col("caption_position")?;
    Ok(StoredBrandKit {
        workspace_id: row.id("workspace_id")?,
        team_id: row.id("team_id")?,
        logo_asset_id: row.opt_id("logo_asset_id")?,
        primary_color: row.col("primary_color")?,
        secondary_color: row.col("secondary_color")?,
        text_color: row.col("text_color")?,
        font: decode("font", &font, parse_font)?,
        caption_preset: decode("caption_preset", &preset, parse_preset)?,
        caption_fill: row.col("caption_fill")?,
        caption_stroke: row.col("caption_stroke")?,
        caption_highlight: row.col("caption_highlight")?,
        caption_position: decode("caption_position", &position, CaptionPlacement::parse)?,
        voice_id: row.col("voice_id")?,
        outro_text: row.col("outro_text")?,
        outro_logo: row.col("outro_logo")?,
        watermark: row.col("watermark")?,
        created_at: row.col("created_at")?,
        updated_at: row.col("updated_at")?,
    })
}

/// The kit for one workspace.
pub async fn find(
    scope: &mut TeamScope<'_>,
    workspace: WorkspaceId,
) -> Result<Option<StoredBrandKit>> {
    let row = sqlx::query(SELECT_KIT)
        .bind(workspace.as_uuid())
        .fetch_optional(scope.conn())
        .await?;
    row.as_ref().map(map).transpose()
}

/// Create or replace a workspace's kit.
pub async fn upsert(
    scope: &mut TeamScope<'_>,
    workspace: WorkspaceId,
    fields: &BrandKitFields,
) -> Result<StoredBrandKit> {
    let row = sqlx::query(UPSERT_KIT)
        .bind(workspace.as_uuid())
        .bind(scope.team().as_uuid())
        .bind(fields.logo_asset_id.map(AssetId::as_uuid))
        .bind(fields.primary_color.as_deref())
        .bind(fields.secondary_color.as_deref())
        .bind(fields.text_color.as_deref())
        .bind(font_str(fields.font))
        .bind(preset_str(fields.caption_preset))
        .bind(fields.caption_fill.as_deref())
        .bind(fields.caption_stroke.as_deref())
        .bind(fields.caption_highlight.as_deref())
        .bind(fields.caption_position.as_str())
        .bind(fields.voice_id.as_deref())
        .bind(fields.outro_text.as_deref())
        .bind(fields.outro_logo)
        .bind(fields.watermark)
        .fetch_one(scope.conn())
        .await?;
    map(&row)
}

/// Remove a workspace's kit. `false` when there was none.
pub async fn delete(scope: &mut TeamScope<'_>, workspace: WorkspaceId) -> Result<bool> {
    let row = sqlx::query("delete from brand_kits where workspace_id = $1 returning workspace_id")
        .bind(workspace.as_uuid())
        .fetch_optional(scope.conn())
        .await?;
    Ok(row.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_vocabularies_match_the_checks() {
        let sql = include_str!("../migrations/0073_brand_kits.sql");
        for font in [FontFamily::Display, FontFamily::Body, FontFamily::Mono] {
            assert!(sql.contains(&format!("'{}'", font_str(font))));
            assert_eq!(parse_font(font_str(font)), Some(font));
        }
        for style in [CaptionStyle::Karaoke, CaptionStyle::Block] {
            assert!(sql.contains(&format!("'{}'", preset_str(style))));
        }
        for place in CaptionPlacement::ALL {
            assert!(sql.contains(&format!("'{}'", place.as_str())));
        }
    }
}
