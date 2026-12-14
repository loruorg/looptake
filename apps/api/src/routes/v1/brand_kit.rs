//! `GET`, `PATCH` and `DELETE /workspaces/{id}/brand-kit`.
//!
//! `PATCH` merges: a field left out keeps its value, `null` clears it.

use axum::extract::State;
use axum::response::Response;
use looptake_core::{AssetId, WorkspaceId};
use looptake_db::brand_kits::{
    BrandKitFields, StoredBrandKit, font_str, parse_font, parse_preset, preset_str,
};

use crate::envelope::ok;
use crate::error::ApiError;
use crate::extract::{Body, Id, Scoped};
use crate::routes::view;
use crate::state::AppState;

/// The kit as the API shows it. `null` fields mean the house default.
#[must_use]
pub fn kit_view(workspace: WorkspaceId, row: Option<&StoredBrandKit>) -> serde_json::Value {
    let fields = row.map_or_else(BrandKitFields::default, fields_of);
    serde_json::json!({
        "workspaceId": workspace,
        "logoAssetId": fields.logo_asset_id,
        "primaryColor": fields.primary_color,
        "secondaryColor": fields.secondary_color,
        "textColor": fields.text_color,
        "font": font_str(fields.font),
        "captions": {
            "preset": preset_str(fields.caption_preset),
            "fill": fields.caption_fill,
            "stroke": fields.caption_stroke,
            "highlight": fields.caption_highlight,
            "position": fields.caption_position.as_str(),
        },
        "voiceId": fields.voice_id,
        "outro": fields.outro_text.as_ref().map(|text| serde_json::json!({
            "text": text,
            "logo": fields.outro_logo,
        })),
        "watermark": fields.watermark,
        "updatedAt": row.map(|row| view::stamp(row.updated_at)),
    })
}

fn fields_of(row: &StoredBrandKit) -> BrandKitFields {
    BrandKitFields {
        logo_asset_id: row.logo_asset_id,
        primary_color: row.primary_color.clone(),
        secondary_color: row.secondary_color.clone(),
        text_color: row.text_color.clone(),
        font: row.font,
        caption_preset: row.caption_preset,
        caption_fill: row.caption_fill.clone(),
        caption_stroke: row.caption_stroke.clone(),
        caption_highlight: row.caption_highlight.clone(),
        caption_position: row.caption_position,
        voice_id: row.voice_id.clone(),
        outro_text: row.outro_text.clone(),
        outro_logo: row.outro_logo,
        watermark: row.watermark,
    }
}

async fn reachable(
    state: &AppState,
    auth: &crate::extract::Auth,
    id: WorkspaceId,
) -> Result<(), ApiError> {
    auth.may_reach(id)?;
    state.store.workspace(auth.team, id).await?;
    Ok(())
}

/// `GET /workspaces/{id}/brand-kit`.
pub async fn fetch(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::WorkspacesRead>,
    Id(id): Id<WorkspaceId>,
) -> Result<Response, ApiError> {
    reachable(&state, &auth, id).await?;
    let row = state.store.brand_kit(auth.team, id).await?;
    Ok(ok(kit_view(id, row.as_ref())))
}

type Patch = serde_json::Map<String, serde_json::Value>;

/// `Some(None)` for an explicit null, `None` when absent.
#[allow(
    clippy::option_option,
    reason = "absent and null mean different things in a merge"
)]
fn text_field(
    body: &Patch,
    key: &str,
    error: &'static str,
) -> Result<Option<Option<String>>, ApiError> {
    match body.get(key) {
        None => Ok(None),
        Some(serde_json::Value::Null) => Ok(Some(None)),
        Some(serde_json::Value::String(value)) => {
            let value = value.trim();
            Ok(Some((!value.is_empty()).then(|| value.to_owned())))
        }
        Some(_) => Err(ApiError::Invalid(error)),
    }
}

fn colour(
    body: &Patch,
    key: &str,
    error: &'static str,
    into: &mut Option<String>,
) -> Result<(), ApiError> {
    if let Some(value) = text_field(body, key, error)? {
        if value
            .as_deref()
            .is_some_and(|value| value.len() != 7 || !looptake_core::is_hex_color(value))
        {
            return Err(ApiError::Invalid(error));
        }
        *into = value;
    }
    Ok(())
}

fn apply(body: &Patch, fields: &mut BrandKitFields) -> Result<(), ApiError> {
    colour(
        body,
        "primaryColor",
        "`primaryColor` must be like #ff0066.",
        &mut fields.primary_color,
    )?;
    colour(
        body,
        "secondaryColor",
        "`secondaryColor` must be like #ff0066.",
        &mut fields.secondary_color,
    )?;
    colour(
        body,
        "textColor",
        "`textColor` must be like #ff0066.",
        &mut fields.text_color,
    )?;
    if let Some(font) = text_field(body, "font", "`font` must be display, body or mono.")? {
        fields.font = match font {
            None => looptake_core::FontFamily::Display,
            Some(font) => parse_font(&font)
                .ok_or(ApiError::Invalid("`font` must be display, body or mono."))?,
        };
    }
    if let Some(captions) = body.get("captions") {
        let captions = captions
            .as_object()
            .ok_or(ApiError::Invalid("`captions` must be an object."))?;
        if let Some(preset) = text_field(
            captions,
            "preset",
            "`captions.preset` must be karaoke or block.",
        )? {
            fields.caption_preset = match preset {
                None => looptake_core::CaptionStyle::Karaoke,
                Some(preset) => parse_preset(&preset).ok_or(ApiError::Invalid(
                    "`captions.preset` must be karaoke or block.",
                ))?,
            };
        }
        colour(
            captions,
            "fill",
            "`captions.fill` must be like #ff0066.",
            &mut fields.caption_fill,
        )?;
        colour(
            captions,
            "stroke",
            "`captions.stroke` must be like #ff0066.",
            &mut fields.caption_stroke,
        )?;
        colour(
            captions,
            "highlight",
            "`captions.highlight` must be like #ff0066.",
            &mut fields.caption_highlight,
        )?;
        if let Some(position) = text_field(
            captions,
            "position",
            "`captions.position` must be top, middle or bottom.",
        )? {
            fields.caption_position = match position {
                None => looptake_core::CaptionPlacement::Bottom,
                Some(position) => looptake_core::CaptionPlacement::parse(&position).ok_or(
                    ApiError::Invalid("`captions.position` must be top, middle or bottom."),
                )?,
            };
        }
    }
    if let Some(voice) = text_field(body, "voiceId", "`voiceId` must be a string.")? {
        if voice
            .as_ref()
            .is_some_and(|voice| voice.chars().count() > looptake_core::brand_kit::MAX_VOICE_ID)
        {
            return Err(ApiError::Invalid("`voiceId` is too long."));
        }
        fields.voice_id = voice;
    }
    match body.get("outro") {
        None => {}
        Some(serde_json::Value::Null) => {
            fields.outro_text = None;
            fields.outro_logo = false;
        }
        Some(serde_json::Value::Object(outro)) => {
            let text = text_field(outro, "text", "`outro.text` must be a string.")?
                .flatten()
                .ok_or(ApiError::Invalid("`outro.text` is required for an outro."))?;
            if text.chars().count() > looptake_core::brand_kit::MAX_KIT_TEXT {
                return Err(ApiError::Invalid("`outro.text` is too long."));
            }
            fields.outro_text = Some(text);
            fields.outro_logo = outro
                .get("logo")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
        }
        Some(_) => return Err(ApiError::Invalid("`outro` must be an object or null.")),
    }
    if let Some(watermark) = body.get("watermark") {
        fields.watermark = watermark
            .as_bool()
            .ok_or(ApiError::Invalid("`watermark` must be true or false."))?;
    }
    Ok(())
}

/// `PATCH /workspaces/{id}/brand-kit`.
pub async fn update(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::WorkspacesWrite>,
    Id(id): Id<WorkspaceId>,
    Body(body): Body<Patch>,
) -> Result<Response, ApiError> {
    reachable(&state, &auth, id).await?;
    let current = state.store.brand_kit(auth.team, id).await?;
    let mut fields = current
        .as_ref()
        .map_or_else(BrandKitFields::default, fields_of);
    apply(&body, &mut fields)?;

    if let Some(value) = body.get("logoAssetId") {
        fields.logo_asset_id = match value {
            serde_json::Value::Null => None,
            serde_json::Value::String(raw) => {
                let asset: AssetId = raw
                    .parse()
                    .map_err(|_| ApiError::Invalid("`logoAssetId` is not a valid id."))?;
                logo_asset(&state, auth.team, id, asset).await?;
                Some(asset)
            }
            _ => return Err(ApiError::Invalid("`logoAssetId` must be an id or null.")),
        };
    }

    let row = state.store.save_brand_kit(auth.team, id, fields).await?;
    Ok(ok(kit_view(id, Some(&row))))
}

/// The logo must be an image in this workspace.
async fn logo_asset(
    state: &AppState,
    team: looptake_core::TeamId,
    workspace: WorkspaceId,
    asset: AssetId,
) -> Result<(), ApiError> {
    let mut page = 1;
    loop {
        let rows = state
            .store
            .assets(
                team,
                workspace,
                crate::store::AssetFilter {
                    kind: Some(looptake_db::AssetKind::Image),
                    ..Default::default()
                },
                looptake_db::Page::new(Some(page), Some(100)),
            )
            .await?;
        if rows.items.iter().any(|row| row.id == asset) {
            return Ok(());
        }
        if rows.items.len() < 100 || page >= 50 {
            return Err(ApiError::Invalid(
                "`logoAssetId` must be an image asset in this workspace.",
            ));
        }
        page += 1;
    }
}

/// `DELETE /workspaces/{id}/brand-kit` — back to the house look.
pub async fn delete(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::WorkspacesWrite>,
    Id(id): Id<WorkspaceId>,
) -> Result<Response, ApiError> {
    reachable(&state, &auth, id).await?;
    let removed = state.store.delete_brand_kit(auth.team, id).await?;
    Ok(ok(
        serde_json::json!({ "workspaceId": id, "removed": removed }),
    ))
}

#[cfg(test)]
mod tests {
    use crate::testing::Harness;

    #[tokio::test]
    async fn a_kit_is_merged_read_back_and_reset() {
        let harness = Harness::new().await;
        let path = format!("/api/v1/workspaces/{}/brand-kit", harness.workspace);
        let empty = harness.get(&path).await;
        assert_eq!(empty.status, 200);
        assert_eq!(
            empty.data()["captions"]["position"],
            serde_json::json!("bottom")
        );

        let saved = harness
            .patch(
                &path,
                serde_json::json!({
                    "primaryColor": "#ff0066",
                    "font": "body",
                    "captions": { "fill": "#ffffff", "highlight": "#00ccff", "position": "top" },
                    "voiceId": "narrator-1",
                    "outro": { "text": "Follow @acme", "logo": false },
                    "watermark": true,
                }),
            )
            .await;
        assert_eq!(saved.status, 200, "{}", saved.body());
        let merged = harness
            .patch(&path, serde_json::json!({ "voiceId": null }))
            .await;
        let data = merged.data();
        assert_eq!(data["primaryColor"], serde_json::json!("#ff0066"));
        assert_eq!(data["captions"]["position"], serde_json::json!("top"));
        assert_eq!(data["voiceId"], serde_json::Value::Null);
        assert_eq!(data["outro"]["text"], serde_json::json!("Follow @acme"));

        let bad = harness
            .patch(&path, serde_json::json!({ "captions": { "fill": "red" } }))
            .await;
        assert_eq!(bad.status, 400);

        let reset = harness.delete(&path).await;
        assert_eq!(reset.data()["removed"], serde_json::json!(true));
    }

    #[tokio::test]
    async fn a_reviewer_reads_the_kit_and_cannot_change_it() {
        let harness = Harness::new().await;
        let session = harness.reviewer_session();
        let path = format!("/api/v1/workspaces/{}/brand-kit", harness.workspace);
        assert_eq!(harness.get_as_session(&session, &path).await.status, 200);
        let refused = harness
            .patch_as_session(&session, &path, serde_json::json!({ "watermark": true }))
            .await;
        assert_eq!(refused.status, 403);
    }
}
