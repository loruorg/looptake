//! [`super::super::OAuthStore`] over `looptake-db`.

use chrono::{DateTime, Utc};
use looptake_core::{TeamId, UserId};
use looptake_db::oauth::{
    Client, CodeRecord, ConnectedApp, Exchange, NewClient, NewCode, NewGrant, NewToken, Request,
    TokenRecord,
};
use uuid::Uuid;

use super::PgStore;
use crate::store::{OAuthStore, Result};

#[async_trait::async_trait]
impl OAuthStore for PgStore {
    async fn register_oauth_client(&self, new: NewClient) -> Result<Client> {
        // Unscoped: a client registers itself before any person signs in.
        looptake_db::oauth::register_client(self.db.unscoped(), &new).await
    }

    async fn upsert_metadata_client(&self, new: NewClient) -> Result<Option<Client>> {
        looptake_db::oauth::upsert_metadata_client(self.db.unscoped(), &new).await
    }

    async fn oauth_client_by_client_id(&self, client_id: &str) -> Result<Option<Client>> {
        looptake_db::oauth::client_by_client_id(self.db.unscoped(), client_id).await
    }

    async fn oauth_client(&self, id: Uuid) -> Result<Option<Client>> {
        looptake_db::oauth::client(self.db.unscoped(), id).await
    }

    async fn create_oauth_request(&self, new: Request, now: DateTime<Utc>) -> Result<Request> {
        looptake_db::oauth::create_request(self.db.unscoped(), &new, now).await
    }

    async fn oauth_request(&self, id: Uuid, now: DateTime<Utc>) -> Result<Option<Request>> {
        looptake_db::oauth::live_request(self.db.unscoped(), id, now).await
    }

    async fn take_oauth_request(&self, id: Uuid, now: DateTime<Utc>) -> Result<Option<Request>> {
        looptake_db::oauth::take_request(self.db.unscoped(), id, now).await
    }

    async fn create_oauth_grant(&self, team: TeamId, grant: NewGrant, code: NewCode) -> Result<()> {
        let mut scope = self.db.scope(team).await?;
        looptake_db::oauth::create_grant(&mut scope, &grant, &code).await?;
        scope.commit().await
    }

    async fn find_oauth_code(&self, code_hash: &[u8]) -> Result<Option<CodeRecord>> {
        // Unscoped: the code is how the token endpoint learns the team.
        looptake_db::oauth::find_code(self.db.unscoped(), code_hash).await
    }

    async fn exchange_oauth_code(
        &self,
        team: TeamId,
        code_hash: &[u8],
        grant: Uuid,
        tokens: Vec<NewToken>,
        at: DateTime<Utc>,
    ) -> Result<Exchange> {
        let mut scope = self.db.scope(team).await?;
        let outcome =
            looptake_db::oauth::exchange_code(&mut scope, code_hash, grant, &tokens, at).await?;
        scope.commit().await?;
        Ok(outcome)
    }

    async fn authenticate_oauth_token(&self, token_hash: &[u8]) -> Result<Option<TokenRecord>> {
        looptake_db::oauth::authenticate(self.db.unscoped(), token_hash).await
    }

    async fn touch_oauth_grant(&self, grant: Uuid, at: DateTime<Utc>) -> Result<()> {
        looptake_db::oauth::touch_grant(self.db.unscoped(), grant, at).await
    }

    async fn rotate_oauth_refresh(
        &self,
        team: TeamId,
        token: Uuid,
        grant: Uuid,
        tokens: Vec<NewToken>,
        at: DateTime<Utc>,
    ) -> Result<Exchange> {
        let mut scope = self.db.scope(team).await?;
        let outcome =
            looptake_db::oauth::rotate_refresh(&mut scope, token, grant, &tokens, at).await?;
        scope.commit().await?;
        Ok(outcome)
    }

    async fn revoke_oauth_grant(&self, team: TeamId, grant: Uuid, at: DateTime<Utc>) -> Result<()> {
        let mut scope = self.db.scope(team).await?;
        looptake_db::oauth::revoke_grant(&mut scope, grant, at).await?;
        scope.commit().await
    }

    async fn revoke_oauth_token(&self, team: TeamId, token: Uuid, at: DateTime<Utc>) -> Result<()> {
        let mut scope = self.db.scope(team).await?;
        looptake_db::oauth::revoke_token(&mut scope, token, at).await?;
        scope.commit().await
    }

    async fn oauth_apps(
        &self,
        team: TeamId,
        user: UserId,
        now: DateTime<Utc>,
    ) -> Result<Vec<ConnectedApp>> {
        let mut scope = self.db.scope(team).await?;
        let rows = looptake_db::oauth::apps(&mut scope, user, now).await?;
        scope.commit().await?;
        Ok(rows)
    }

    async fn revoke_oauth_app(
        &self,
        team: TeamId,
        user: UserId,
        client: Uuid,
        at: DateTime<Utc>,
    ) -> Result<u64> {
        let mut scope = self.db.scope(team).await?;
        let count = looptake_db::oauth::revoke_app(&mut scope, user, client, at).await?;
        scope.commit().await?;
        Ok(count)
    }
}
