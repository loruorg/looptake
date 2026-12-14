//! Publishing through `ViceVox`: upload, post, status and insights.
//!
//! Every post goes out through one [`SocialPlatform`]: [`ViceVox`] in production, [`FakePlatform`]
//! in tests. Calls that create something never retry blind: a timed-out `POST` may have succeeded,
//! so the post action carries an `Idempotency-Key`. [`TokenVault`] seals every `ViceVox` secret; see
//! [`vault`]. [`FakePlatform`] runs the same validation and lifecycle as [`ViceVox`].

use std::fmt;

use async_trait::async_trait;

use crate::error::ProviderResult;

pub mod fake;
mod types;
pub mod vault;
pub mod vicevox;

pub use fake::{FakePlatform, RecordedPublish};
pub use types::{
    AccountCredentials, Insights, Interaction, Privacy, PublishCopy, PublishHandle, PublishReceipt,
    PublishRequest, PublishState, PublishedPost, StagedMedia, TikTokOptions, UNTITLED,
    UploadSource, derived_title,
};
pub use vault::{SealedToken, TOKEN_ENVELOPE_VERSION, TokenAad, TokenVault};
pub use vicevox::connection::{
    ConnectionError, ConnectionLock, ConnectionStore, Connector, MemoryConnections, NOT_CONNECTED,
    RECONNECT, REFUSED,
};
pub use vicevox::oauth::{OAuth as ViceVoxOAuth, Registration as ViceVoxRegistration};
pub use vicevox::{Identity, ViceVox};

/// The name `ViceVox` errors are attributed under.
const PROVIDER: &str = "vicevox";

/// Everything Looptake does with a connected account, in lifecycle order.
///
/// Apps hold one `Arc<dyn SocialPlatform>`: [`ViceVox`], or [`FakePlatform`] in tests.
#[async_trait]
pub trait SocialPlatform: fmt::Debug + Send + Sync {
    /// Check the account and upload the video, before the publish claim.
    ///
    /// Nothing reaches the audience, so the worker retries a retriable failure and settles a
    /// terminal one. Returns the request with [`PublishRequest::staged`] set.
    async fn stage(
        &self,
        credentials: &AccountCredentials,
        request: PublishRequest,
    ) -> ProviderResult<PublishRequest>;

    /// Start a publish.
    ///
    /// Returns once `ViceVox` accepts the post action, *before* the post is live. The receipt
    /// carries the handle to poll with. An unstaged request is staged first.
    async fn publish(
        &self,
        credentials: &AccountCredentials,
        request: &PublishRequest,
    ) -> ProviderResult<PublishReceipt>;

    /// Ask where a publish is.
    async fn poll_publish_status(
        &self,
        credentials: &AccountCredentials,
        handle: &PublishHandle,
    ) -> ProviderResult<PublishReceipt>;

    /// Read a published post's numbers. `post` is the post's URL, else its id from the receipt.
    async fn fetch_insights(
        &self,
        credentials: &AccountCredentials,
        post: &str,
    ) -> ProviderResult<Insights>;
}
