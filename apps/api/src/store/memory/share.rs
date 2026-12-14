//! [`super::super::ShareStore`] over the in-memory tables, applying the statements' predicates.

use looptake_core::{Clock as _, TeamId};
use looptake_db::DbError;
use looptake_db::shares::{ResolvedShare, ShareEdit, ShareLink, ShareTarget};

use super::{Inner, MemoryStore};
use crate::store::{Result, ShareStore};

impl Inner {
    /// The composite foreign keys: a link names a take or an asset of its own team.
    fn names_own_item(&self, team: TeamId, target: ShareTarget) -> bool {
        match target {
            ShareTarget::Take(id) => self
                .lab_items
                .iter()
                .any(|(owner, row)| *owner == team && row.id == id),
            ShareTarget::Asset(id) => self.asset_index(team, id).is_some(),
        }
    }
}

#[async_trait::async_trait]
impl ShareStore for MemoryStore {
    async fn share_link(&self, team: TeamId, target: ShareTarget) -> Result<Option<ShareLink>> {
        Ok(self
            .inner
            .lock()
            .share_links
            .iter()
            .find(|(owner, row)| *owner == team && row.target == target)
            .map(|(_, row)| row.clone()))
    }

    async fn put_share_link(&self, team: TeamId, edit: ShareEdit) -> Result<(ShareLink, bool)> {
        let now = self.clock.now();
        let title = edit.title.as_deref().map(str::trim);
        let valid =
            |text: &str| !text.is_empty() && text.chars().count() <= looptake_db::shares::MAX_TITLE;
        if !title.is_none_or(valid) || !valid(edit.default_title.trim()) {
            return Err(DbError::InvalidRow {
                detail: "share_links_title_present".to_owned(),
            });
        }
        let mut inner = self.inner.lock();
        if !inner.names_own_item(team, edit.target) {
            let constraint = match edit.target {
                ShareTarget::Take(_) => "share_links_lab_item_fk",
                ShareTarget::Asset(_) => "share_links_asset_fk",
            };
            return Err(DbError::InvalidRow {
                detail: constraint.to_owned(),
            });
        }
        // `on conflict ... do update`: the token and the id stay.
        if let Some((_, row)) = inner
            .share_links
            .iter_mut()
            .find(|(owner, row)| *owner == team && row.target == edit.target)
        {
            if let Some(title) = title {
                title.clone_into(&mut row.title);
            }
            if let Some(show) = edit.show_prompt {
                row.show_prompt = show;
            }
            row.updated_at = now;
            return Ok((row.clone(), false));
        }
        let row = ShareLink {
            id: edit.id,
            target: edit.target,
            token: edit.token,
            title: title
                .unwrap_or_else(|| edit.default_title.trim())
                .to_owned(),
            show_prompt: edit.show_prompt.unwrap_or(false),
            created_by: edit.created_by,
            created_at: now,
            updated_at: now,
        };
        inner.share_links.push((team, row.clone()));
        Ok((row, true))
    }

    async fn delete_share_link(&self, team: TeamId, target: ShareTarget) -> Result<bool> {
        let mut inner = self.inner.lock();
        let before = inner.share_links.len();
        inner
            .share_links
            .retain(|(owner, row)| !(*owner == team && row.target == target));
        Ok(inner.share_links.len() < before)
    }

    async fn resolve_share_link(&self, token: &str) -> Result<Option<ResolvedShare>> {
        Ok(self
            .inner
            .lock()
            .share_links
            .iter()
            .find(|(_, row)| row.token == token)
            .map(|(team, row)| ResolvedShare {
                team_id: *team,
                target: row.target,
                title: row.title.clone(),
                show_prompt: row.show_prompt,
            }))
    }
}
