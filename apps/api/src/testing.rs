//! The test harness: a whole application over in-memory fakes.
//!
//! [`Harness`] drives the real [`crate::routes::router`] with `tower::ServiceExt::oneshot`, because
//! most guarantees live in extractors and layers. The fixture: one Growth team with seeded users,
//! workspaces, accounts, content, posts, an automation, an influencer and ledger entries, plus a
//! second team for cross-tenant tests. `expect` is allowed: clippy treats this module as
//! production.
#![allow(clippy::expect_used, reason = "test-only code; see the module docs")]

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt as _;
use looptake_core::{
    AccountId, AccountStatus, ApiKeyId, AutomationId, AutomationStatus, Cadence, ContentId,
    FixedClock, Format, GROUND_COLOR, GenerationId, GenerationStatus, InfluencerId, Palette,
    Platform, PostId, PostStatus, RenderStatus, Scope, ScopeSet, SeededEntropy, TeamId, Trend,
    TrendId, TrendKind, UserId, VideoId, VideoStatus, WorkspaceId,
};
use looptake_db::teams::members::Role;
use tower::ServiceExt as _;

use looptake_core::{Clock as _, Entropy as _};

use crate::store::IdentityStore as _;
use crate::store::InsightStore as _;

use crate::config::APP_KEY_BYTES;
use crate::state::{AppState, Settings};
use crate::store::MemoryStore;

/// The instant every test runs at. Fixed, so a period boundary, a token expiry and a TOTP window
/// are all things a test can sit exactly on.
pub const NOW: &str = "2026-08-12T09:00:00Z";

/// The address `LOOPTAKE_ADMIN_EMAILS` lists in the harness.
pub const PLATFORM_ADMIN_EMAIL: &str = "ops@looptake.test";

/// One response, already read.
#[derive(Debug, Clone)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    body: String,
}

impl Reply {
    /// The whole body, as text.
    #[must_use]
    pub fn text(&self) -> String {
        self.body.clone()
    }

    /// The body as JSON. Panics on a non-JSON body, which in a test is the right answer: every
    /// response this API produces is JSON, and one that is not is the bug.
    #[must_use]
    pub fn body(&self) -> serde_json::Value {
        serde_json::from_str(&self.body).unwrap_or(serde_json::Value::Null)
    }

    /// The `data` member.
    #[must_use]
    pub fn data(&self) -> serde_json::Value {
        self.body()["data"].clone()
    }

    /// `error.type`, for a failure.
    #[must_use]
    pub fn error_type(&self) -> Option<String> {
        self.body()["error"]["type"].as_str().map(str::to_owned)
    }

    /// `error.message`, for a failure.
    #[must_use]
    pub fn message(&self) -> String {
        self.body()["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }

    /// One header, first value.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<String> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
    }
}

/// The address the seeded admin registers with.
///
/// A constant because the fixture that seeds the row and [`Harness::admin_email`] must agree; the
/// account-closure tests check the address is released.
const ADMIN_EMAIL: &str = "admin@northwind.example";

/// The application, its store, and the ids a test needs.
pub struct Harness {
    pub app: Router,
    pub store: Arc<MemoryStore>,
    /// The object store, as the concrete fake rather than as `dyn ObjectStore`.
    ///
    /// Needed to complete a presigned upload with `upload_to_presigned`, which is not on the trait.
    pub storage: Arc<looptake_storage::MemoryStore>,
    /// Stripe, as the scriptable fake, so a webhook test can answer the subscription read.
    pub stripe: Arc<crate::billing::FakeStripe>,
    /// The crypto payment server, as a fake that records each invoice.
    pub turmite: Arc<crate::billing::FakeTurmite>,
    pub state: AppState,
    /// The clock, as the movable fake rather than as `dyn Clock`.
    ///
    /// Needed to cross a period boundary with `FixedClock::set`, which is
    /// not on the trait.
    pub clock: Arc<FixedClock>,

    pub team: TeamId,
    pub user: UserId,
    pub email: String,
    pub password: String,
    pub member_email: String,
    /// A key with every scope.
    pub key: String,
    /// A session token for the owner.
    pub session: String,

    pub workspace: WorkspaceId,
    /// A second workspace in the same team with no brand context.
    pub bare_workspace: WorkspaceId,
    /// A `ViceVox` account on TikTok.
    pub tiktok_account: AccountId,
    /// A `ViceVox` account on YouTube.
    pub youtube_account: AccountId,
    pub generation: GenerationId,
    pub content: ContentId,
    pub pending_content: ContentId,
    pub post: PostId,
    pub automation: AutomationId,
    pub influencer: InfluencerId,
    pub refunded_video: VideoId,

    /// Another tenant's ids, for the tests that must not be able to reach them.
    ///
    /// The team itself is here too: nothing in the API creates rows for another team, so tests seed
    /// them directly under this id.
    pub other_team: TeamId,
    pub other_workspace: WorkspaceId,
    pub other_account: AccountId,
    pub other_content: ContentId,
    pub other_influencer: InfluencerId,

    entropy: Arc<SeededEntropy>,
    admin: UserId,
    member: UserId,
    reviewer: UserId,
    contributor: UserId,
}

impl std::fmt::Debug for Harness {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Harness")
            .field("team", &self.team)
            .field("workspace", &self.workspace)
            .finish_non_exhaustive()
    }
}

impl Harness {
    /// Build the application and seed the fixture.
    ///
    /// `async` because seeding puts the rendered object through `ObjectStore::put`.
    pub async fn new() -> Self {
        let clock = Arc::new(FixedClock::parse(NOW).expect("a fixed instant"));
        let entropy = Arc::new(SeededEntropy::for_tests(0x0BE1));
        let store = Arc::new(MemoryStore::new(clock.clone()));
        let now = clock.now();

        // ── the tenant ──────────────────────────────────────────────────
        let team = TeamId::generate(entropy.as_ref());
        let user = UserId::generate(entropy.as_ref());
        let admin = UserId::generate(entropy.as_ref());
        let member = UserId::generate(entropy.as_ref());
        // The two narrow seats, seeded so a test can prove what a reviewer or contributor cannot
        // do.
        let reviewer = UserId::generate(entropy.as_ref());
        let contributor = UserId::generate(entropy.as_ref());
        let workspace = WorkspaceId::generate(entropy.as_ref());
        let bare_workspace = WorkspaceId::generate(entropy.as_ref());

        store.put_team(looptake_db::teams::Team {
            id: team,
            name: "Northwind".to_owned(),
            slug: "northwind".to_owned(),
            deleted_at: None,
            created_at: now,
            updated_at: now,
        });

        let password = "correct horse battery staple".to_owned();
        let hash = crate::crypto::hash_password(&password, entropy.as_ref()).expect("hashed");
        let email = "owner@northwind.example".to_owned();
        let member_email = "member@northwind.example".to_owned();

        for (id, address, role) in [
            (user, email.clone(), Role::Owner),
            (admin, ADMIN_EMAIL.to_owned(), Role::Admin),
            (member, member_email.clone(), Role::Editor),
            (
                reviewer,
                "reviewer@northwind.example".to_owned(),
                Role::Reviewer,
            ),
            (
                contributor,
                "contributor@northwind.example".to_owned(),
                Role::Contributor,
            ),
        ] {
            store.put_user(looptake_db::users::User {
                id,
                email: address,
                password_hash: hash.clone(),
                display_name: None,
                avatar_url: None,
                totp_secret_encrypted: None,
                totp_confirmed_at: None,
                email_verified_at: Some(now),
                last_login_at: None,
                last_team_id: Some(team),
                deleted_at: None,
                created_at: now,
                updated_at: now,
                is_platform_admin: false,
                disabled_at: None,
            });
            store.put_member(looptake_db::teams::members::TeamMember {
                id: looptake_core::uuid_v4(entropy.as_ref()),
                team_id: team,
                user_id: id,
                role,
                invited_by: None,
                invited_at: None,
                accepted_at: Some(now),
                workspace_ids: None,
                created_at: now,
            });
        }

        for (id, name, is_default, url) in [
            (
                workspace,
                "Northwind",
                true,
                Some("https://northwind.example"),
            ),
            (bare_workspace, "Second", false, None),
        ] {
            store.put_workspace(looptake_db::workspaces::Workspace {
                id,
                team_id: team,
                name: name.to_owned(),
                slug: name.to_lowercase(),
                website_url: url.map(str::to_owned),
                logo_url: None,
                timezone: "Europe/Lisbon".to_owned(),
                is_default,
                approval_required: false,
                archived_at: None,
                created_at: now,
                updated_at: now,
            });
        }

        store.put_brand(
            workspace,
            looptake_db::brand::StoredBrandContext {
                id: looptake_core::uuid_v4(entropy.as_ref()),
                context: brand_context(workspace, now),
                created_at: now,
                updated_at: now,
            },
        );

        // ── the catalogue ────────────────────────────────────────────────
        let tiktok_account = AccountId::generate(entropy.as_ref());
        let youtube_account = AccountId::generate(entropy.as_ref());
        for (id, network, handle) in [
            (tiktok_account, "tiktok", "@northwind"),
            (youtube_account, "youtube", "Northwind"),
        ] {
            store.put_account(looptake_db::accounts::SocialAccount {
                id,
                workspace_id: workspace,
                vicevox_platform: network.to_owned(),
                remote_account_id: format!("remote-{network}"),
                handle: handle.to_owned(),
                display_name: Some("Northwind".to_owned()),
                avatar_url: None,
                owner_type: looptake_db::OwnerType::Brand,
                influencer_id: None,
                status: AccountStatus::Connected,
                connected_at: now,
                last_error: None,
                created_at: now,
                updated_at: now,
            });
        }

        store.put_asset(looptake_db::assets::Asset {
            id: looptake_core::AssetId::generate(entropy.as_ref()),
            workspace_id: workspace,
            kind: looptake_db::AssetKind::Video,
            category: Some("b-roll".to_owned()),
            name: "Warehouse aisle, slow pan".to_owned(),
            url: "https://cdn.looptake.test/clip.mp4".to_owned(),
            // The state `POST /assets` leaves before ingest: the customer's own address, nothing
            // that ages out. Re-signing tests seed their own stored rows.
            url_expires_at: None,
            storage_key: None,
            bytes: Some(4_812_004),
            width: Some(1080),
            height: Some(1920),
            duration_ms: Some(9_200),
            checksum: None,
            turbo_enabled: true,
            source: looptake_db::AssetSource::Import,
            liked: false,
            lab_item_id: None,
            created_at: now,
            updated_at: now,
        });

        let influencer = InfluencerId::generate(entropy.as_ref());
        store.put_influencer(looptake_db::influencers::Influencer {
            id: influencer,
            workspace_id: workspace,
            name: "Mara".to_owned(),
            image_url: "https://cdn.looptake.test/mara.jpg".to_owned(),
            description: Some("Shop owner turned operations nerd.".to_owned()),
            niche: Some("retail".to_owned()),
            gender: Some("female".to_owned()),
            age: Some(34),
            ethnicity: None,
            tags: vec!["retail".to_owned()],
            voice_id: Some("voice_warm_en_3".to_owned()),
            status: VideoStatus::Ready,
            // Attested: the seeded presenter is a real person whose release the team holds.
            consent_status: Some(looptake_core::ConsentStatus::Attested),
            usage_micros: 10,
            preview_video_url: None,
            refunded_at: None,
            provider: None,
            provider_job_id: None,
            last_error: None,
            created_at: now,
            updated_at: now,
        });

        let refunded_video = VideoId::generate(entropy.as_ref());
        store.put_video(looptake_db::influencers::InfluencerVideo {
            id: refunded_video,
            workspace_id: workspace,
            influencer_id: influencer,
            script: "A stockout does not cost you one sale.".to_owned(),
            language: "en".to_owned(),
            duration_s: 12,
            mode: Some("studio".to_owned()),
            status: VideoStatus::Failed,
            video_url: None,
            thumbnail_url: None,
            usage_micros: 60,
            // Refunded, so every read has to report zero spent.
            refunded_at: Some(now),
            provider: None,
            provider_job_id: None,
            last_error: Some("the provider refused".to_owned()),
            created_at: now,
            updated_at: now,
        });

        store.put_trend(looptake_db::trends::Observation {
            trend: Trend {
                id: TrendId::generate(entropy.as_ref()),
                platform: Platform::TikTok,
                kind: TrendKind::Sound,
                title: "Slowed piano loop, 92 bpm".to_owned(),
                metric: 41_000,
                observed_at: now,
            },
            delta_bp: None,
            metadata: serde_json::json!({}),
            observed_on: now.date_naive(),
        });

        // ── content and posts ────────────────────────────────────────────
        let generation = GenerationId::generate(entropy.as_ref());
        let deck = sample_deck();
        store.put_generation(looptake_db::generations::Generation {
            id: generation,
            workspace_id: workspace,
            format: Format::WallOfText,
            caption: "One stockout costs more than a year of forecasting".to_owned(),
            post_caption: "The maths nobody runs before they run out.".to_owned(),
            hashtags: vec!["#retail".to_owned()],
            why: Some(
                "The pricing objection, answered with the cost of the alternative.".to_owned(),
            ),
            angle: Some("The cost of one stockout".to_owned()),
            deck: Some(deck.clone()),
            status: GenerationStatus::Pending,
            automation_id: None,
            influencer_id: None,
            remix_source_id: None,
            score: Some(78),
            review: Some(looptake_core::SafetyReview::passed()),
            content_id: None,
            created_at: now,
            updated_at: now,
        });

        let content = ContentId::generate(entropy.as_ref());
        store.put_content(looptake_db::content::Content {
            id: content,
            workspace_id: workspace,
            generation_id: Some(generation),
            format: Format::WallOfText,
            deck: Some(deck.clone()),
            render_status: RenderStatus::Ready,
            media: vec![looptake_db::content::MediaAsset {
                kind: "video".to_owned(),
                url: "https://cdn.looptake.test/final.mp4".to_owned(),
                width: Some(1080),
                height: Some(1920),
                duration_ms: Some(8_000),
                frame_ms: None,
            }],
            output_url: Some("https://cdn.looptake.test/final.mp4".to_owned()),
            thumbnail_url: None,
            storage_key: None,
            duration_ms: Some(8_000),
            content_hash: None,
            usage_micros: 0,
            refunded_at: None,
            rendered_at: Some(now),
            last_error: None,
            created_at: now,
            updated_at: now,
        });

        let pending_content = ContentId::generate(entropy.as_ref());
        store.put_content(looptake_db::content::Content {
            id: pending_content,
            render_status: RenderStatus::Pending,
            media: Vec::new(),
            output_url: None,
            rendered_at: None,
            ..clone_content(&store, content)
        });

        let post = PostId::generate(entropy.as_ref());
        store.put_post(
            looptake_db::posts::Post {
                id: post,
                workspace_id: workspace,
                content_id: Some(content),
                status: PostStatus::Posted,
                render_status: RenderStatus::Ready,
                schedule_kind: looptake_db::ScheduleKind::Scheduled,
                scheduled_time: Some(now - chrono::Duration::days(2)),
                timezone: "Europe/Lisbon".to_owned(),
                caption: "The maths nobody runs before they run out.".to_owned(),
                hashtags: vec!["#retail".to_owned()],
                owner_type: looptake_db::OwnerType::Brand,
                influencer_id: None,
                automation_id: None,
                idempotency_key: None,
                approval_status: None,
                // Silent, like every row before `0036`. TikTok demands no declaration, so this is
                // also current.
                declarations: looptake_core::Declarations::default(),
                approval_batch_id: None,
                approval_decided_by: None,
                approval_decided_at: None,
                approval_note: None,
                sandbox: false,
                published_at: Some(now - chrono::Duration::days(2)),
                last_error: None,
                created_at: now - chrono::Duration::days(3),
                updated_at: now,
            },
            vec![looptake_db::posts::PostTarget {
                id: looptake_core::uuid_v4(entropy.as_ref()),
                post_id: post,
                account_id: tiktok_account,
                status: PostStatus::Posted,
                platform_post_id: Some("7412998812".to_owned()),
                post_url: Some("https://www.tiktok.com/@northwind/video/7412998812".to_owned()),
                last_error: None,
                copy: looptake_core::CopyOverride::default(),
                views: 4_820,
                likes: 311,
                comments: 24,
                shares: 61,
                saves: 88,
                analytics_fetched_at: Some(now),
                published_at: Some(now - chrono::Duration::days(2)),
            }],
        );

        // An automation in `review` with one published and one scheduled post, so cancelling it
        // has something to keep and something to cancel.
        let automation = AutomationId::generate(entropy.as_ref());
        store.put_automation(looptake_db::automations::Automation {
            id: automation,
            workspace_id: workspace,
            name: "September daily".to_owned(),
            status: AutomationStatus::Review,
            cadence: sample_cadence(),
            selected_accounts: serde_json::json!({ "vicevox": [tiktok_account] }),
            settings: serde_json::json!({ "formats": ["walloftext"] }),
            owner_type: looptake_db::OwnerType::Brand,
            influencer_id: None,
            tiktok_options: serde_json::json!({}),
            declarations: looptake_core::Declarations::default(),
            scheduled_through: None,
            launched_at: None,
            paused_at: None,
            completed_at: None,
            cancelled_at: None,
            created_at: now,
            updated_at: now,
        });
        for (index, status) in [PostStatus::Posted, PostStatus::Scheduled]
            .into_iter()
            .enumerate()
        {
            let id = PostId::generate(entropy.as_ref());
            store.put_post(
                looptake_db::posts::Post {
                    id,
                    workspace_id: workspace,
                    content_id: Some(content),
                    status,
                    render_status: RenderStatus::Ready,
                    schedule_kind: looptake_db::ScheduleKind::Scheduled,
                    scheduled_time: Some(
                        now + chrono::Duration::days(i64::try_from(index).unwrap_or(0) + 1),
                    ),
                    timezone: "Europe/Lisbon".to_owned(),
                    caption: format!("Automation post {index}"),
                    hashtags: Vec::new(),
                    owner_type: looptake_db::OwnerType::Brand,
                    influencer_id: None,
                    automation_id: Some(automation),
                    idempotency_key: None,
                    approval_status: None,
                    declarations: looptake_core::Declarations::default(),
                    approval_batch_id: None,
                    approval_decided_by: None,
                    approval_decided_at: None,
                    approval_note: None,
                    sandbox: false,
                    published_at: None,
                    last_error: None,
                    created_at: now,
                    updated_at: now,
                },
                Vec::new(),
            );
            // The automation's own suggestions, which `GET /generations` must not return.
            store.put_generation(looptake_db::generations::Generation {
                id: GenerationId::generate(entropy.as_ref()),
                workspace_id: workspace,
                format: Format::Slideshow,
                caption: format!("Automation suggestion {index}"),
                post_caption: String::new(),
                hashtags: Vec::new(),
                why: None,
                angle: None,
                deck: Some(deck.clone()),
                status: GenerationStatus::Pending,
                automation_id: Some(automation),
                influencer_id: None,
                remix_source_id: None,
                score: Some(60),
                review: Some(looptake_core::SafetyReview::passed()),
                content_id: None,
                created_at: now,
                updated_at: now,
            });
        }

        // ── the plan ─────────────────────────────────────────────────────
        // Ultra for a year with ten seats, so feature tests have room; `drain` uses it up. A receipt from before
        // plans, for the billing history.
        store.put_subscription(
            team,
            looptake_core::Subscription {
                plan: looptake_core::PlanId::Ultra,
                interval: looptake_core::Interval::Yearly,
                // More seats than the seeded members, so invites have room.
                seats: 10,
                status: looptake_core::SubscriptionStatus::Active,
                source: looptake_core::Source::Grant,
                started_at: now,
                period_start: now,
                period_end: now + chrono::Duration::days(365),
                budget_override: None,
                parallel_jobs_override: None,
            },
        );
        store.put_receipt(looptake_db::billing::Receipt {
            id: looptake_core::uuid_v4(entropy.as_ref()),
            team_id: team,
            amount_cents: 2_000,
            currency: "usd".to_owned(),
            method: "card".to_owned(),
            receipt_url: Some("https://pay.stripe.test/receipt".to_owned()),
            created_at: now - chrono::Duration::days(40),
        });

        // ── the other tenant ─────────────────────────────────────────────
        let other_team = TeamId::generate(entropy.as_ref());
        let other_workspace = WorkspaceId::generate(entropy.as_ref());
        let other_account = AccountId::generate(entropy.as_ref());
        let other_content = ContentId::generate(entropy.as_ref());
        let other_influencer = InfluencerId::generate(entropy.as_ref());
        store.put_team(looptake_db::teams::Team {
            id: other_team,
            name: "Someone Else".to_owned(),
            slug: "someone-else".to_owned(),
            deleted_at: None,
            created_at: now,
            updated_at: now,
        });
        store.put_workspace(looptake_db::workspaces::Workspace {
            id: other_workspace,
            team_id: other_team,
            name: "Elsewhere".to_owned(),
            slug: "elsewhere".to_owned(),
            website_url: None,
            logo_url: None,
            timezone: "UTC".to_owned(),
            is_default: true,
            approval_required: false,
            archived_at: None,
            created_at: now,
            updated_at: now,
        });
        store.put_account(looptake_db::accounts::SocialAccount {
            id: other_account,
            workspace_id: other_workspace,
            vicevox_platform: "tiktok".to_owned(),
            remote_account_id: "remote-elsewhere".to_owned(),
            handle: "@elsewhere".to_owned(),
            display_name: None,
            avatar_url: None,
            owner_type: looptake_db::OwnerType::Brand,
            influencer_id: None,
            status: AccountStatus::Connected,
            connected_at: now,
            last_error: None,
            created_at: now,
            updated_at: now,
        });
        store.put_content(looptake_db::content::Content {
            id: other_content,
            workspace_id: other_workspace,
            generation_id: None,
            format: Format::WallOfText,
            deck: None,
            render_status: RenderStatus::Ready,
            media: Vec::new(),
            output_url: None,
            thumbnail_url: None,
            storage_key: None,
            duration_ms: None,
            content_hash: None,
            usage_micros: 0,
            refunded_at: None,
            rendered_at: None,
            last_error: None,
            created_at: now,
            updated_at: now,
        });
        store.put_influencer(looptake_db::influencers::Influencer {
            id: other_influencer,
            workspace_id: other_workspace,
            name: "Somebody".to_owned(),
            image_url: "https://cdn.looptake.test/other.jpg".to_owned(),
            description: None,
            niche: None,
            gender: None,
            age: None,
            ethnicity: None,
            tags: Vec::new(),
            voice_id: None,
            status: VideoStatus::Ready,
            // Deliberately `None`: a row from before `0030`, so the grandfather rule has a fixture.
            consent_status: None,
            usage_micros: 10,
            preview_video_url: None,
            refunded_at: None,
            provider: None,
            provider_job_id: None,
            last_error: None,
            created_at: now,
            updated_at: now,
        });

        // ── the credentials ──────────────────────────────────────────────
        let minted =
            crate::crypto::mint_api_key(entropy.as_ref(), crate::crypto::KeyEnvironment::Live);
        store.put_api_key(
            looptake_db::api_keys::ApiKeyRecord {
                id: ApiKeyId::generate(entropy.as_ref()),
                team_id: team,
                name: "Test key".to_owned(),
                key_prefix: crate::crypto::LIVE_PREFIX.to_owned(),
                public_id: minted.public_id.clone(),
                scopes: ScopeSet::all(),
                workspace_id: None,
                last_used_at: None,
                expires_at: None,
                revoked_at: None,
                created_by: Some(user),
                created_at: now,
                admin: false,
            },
            minted.hash.clone(),
        );

        let storage = Arc::new(looptake_storage::MemoryStore::new(
            Arc::clone(&clock) as Arc<dyn looptake_core::Clock>
        ));
        let stripe = Arc::new(crate::billing::FakeStripe::default());
        let turmite = Arc::new(crate::billing::FakeTurmite::new());
        let state = build_state(&store, &storage, &clock, &entropy, &stripe, &turmite);

        // ── the team's ViceVox connection ────────────────────────────────
        //
        // A pasted key, sealed as `vicevox::connect_api_key` seals it, so a disconnect and a
        // reconnect start from a working connection.
        {
            use crate::store::ViceVoxStore as _;

            let key = looptake_providers::ApiKey::new(FIXTURE_VICEVOX_KEY).expect("a key");
            let credential = state
                .connector
                .api_key(team, &key)
                .expect("the fixture seals a key");
            store
                .save_vicevox_connection(
                    team,
                    &looptake_db::vicevox::NewConnection {
                        credential: &credential,
                        scopes: &looptake_core::VICEVOX_SCOPES.map(str::to_owned),
                        organization: Some("Northwind"),
                        connected_by: Some(user),
                        connected_at: clock.now(),
                    },
                )
                .await
                .expect("the fixture connects ViceVox");
        }

        // ── the object behind the seeded render ──────────────────────────
        //
        // A `ready` row carries an object, as the worker's `ReadyRender::storage_key` guarantees.
        // The one test about a `ready` row with no key builds it by hand.
        {
            use looptake_storage::ObjectStore as _;

            let key = looptake_storage::StorageKey::new(
                team,
                workspace,
                looptake_storage::ObjectKind::Render,
                content.as_uuid(),
                "final.mp4",
            )
            .expect("the fixture's storage key is well formed");
            storage
                .put(
                    &key,
                    bytes::Bytes::from_static(b"\0\0\0\x14ftypisom\0\0\0\0isomiso2"),
                    &looptake_storage::PutOptions::for_key(&key),
                )
                .await
                .expect("the fixture stores the render");
            store.with_content(content, |row| row.storage_key = Some(key.to_path()));
        }

        let app = crate::routes::router(state.clone());
        let harness = Self {
            app,
            store,
            storage,
            stripe,
            turmite,
            state,
            clock,
            team,
            user,
            email,
            password,
            member_email,
            key: minted.secret,
            session: String::new(),
            workspace,
            bare_workspace,
            tiktok_account,
            youtube_account,
            generation,
            content,
            pending_content,
            post,
            automation,
            influencer,
            refunded_video,
            other_team,
            other_workspace,
            other_account,
            other_content,
            other_influencer,
            entropy,
            admin,
            reviewer,
            contributor,
            member,
        };
        let session = harness.session_for(user);
        Self { session, ..harness }
    }

    /// Mint a session token for one of the seeded users.
    pub fn session_for(&self, user: UserId) -> String {
        let token = self.entropy.token(32);
        self.store.put_session(
            looptake_db::sessions::Session {
                id: looptake_core::uuid_v4(self.entropy.as_ref()),
                user_id: user,
                team_id: Some(self.team),
                user_agent: None,
                ip_address: None,
                expires_at: self.state.clock.now() + chrono::Duration::days(30),
                revoked_at: None,
                last_seen_at: self.state.clock.now(),
                created_at: self.state.clock.now(),
            },
            crate::crypto::digest(&token),
        );
        token
    }

    /// A session for the seeded admin.
    #[must_use]
    pub fn admin_session(&self) -> String {
        self.session_for(self.admin)
    }

    /// A session for the seeded member.
    #[must_use]
    pub fn member_session(&self) -> String {
        self.session_for(self.member)
    }

    /// A session for the seeded reviewer: approve and reject, and nothing else.
    #[must_use]
    pub fn reviewer_session(&self) -> String {
        self.session_for(self.reviewer)
    }

    /// A session for the seeded contributor: create and schedule, and never approve.
    #[must_use]
    pub fn contributor_session(&self) -> String {
        self.session_for(self.contributor)
    }

    /// The reviewer's user id, so a test can assert *who* a decision was attributed to rather than
    /// that it was attributed to somebody.
    #[must_use]
    pub const fn reviewer_id(&self) -> UserId {
        self.reviewer
    }

    /// The admin's user id and address.
    ///
    /// The admin, not the owner, is the fixture for closing an account: the owner is the team's
    /// only owner, which the closure gate refuses.
    #[must_use]
    pub const fn admin_id(&self) -> UserId {
        self.admin
    }

    /// The address the admin registered with, from the constant the fixture seeds it from.
    #[must_use]
    pub const fn admin_email(&self) -> &'static str {
        ADMIN_EMAIL
    }

    /// Reduce the seeded team to one owner with nothing left running.
    ///
    /// The one shape `Harness::new` does not produce, and the one account closure must allow: no
    /// colleague to strand, no key acting on, no post to publish later. It removes only what a
    /// customer can remove from a screen.
    pub fn strip_to_solo_owner(&self) {
        self.store.strip_to_solo_owner(self.team, self.user);
    }

    /// Put one scheduled post in the seeded workspace, and answer with its id.
    ///
    /// Scheduled and in the future: the only combination that means "this will publish".
    pub fn schedule_a_post(&self) -> PostId {
        let id = PostId::generate(self.entropy.as_ref());
        let now = self.state.clock.now();
        self.store.put_post(
            looptake_db::posts::Post {
                id,
                workspace_id: self.workspace,
                content_id: Some(self.content),
                status: PostStatus::Scheduled,
                render_status: RenderStatus::Ready,
                schedule_kind: looptake_db::ScheduleKind::Scheduled,
                scheduled_time: Some(now + chrono::Duration::days(3)),
                timezone: "Europe/Lisbon".to_owned(),
                caption: "Still going out on Thursday.".to_owned(),
                hashtags: Vec::new(),
                owner_type: looptake_db::OwnerType::Brand,
                influencer_id: None,
                automation_id: None,
                idempotency_key: None,
                approval_status: None,
                approval_batch_id: None,
                approval_decided_by: None,
                approval_decided_at: None,
                approval_note: None,
                declarations: looptake_core::Declarations::default(),
                sandbox: false,
                published_at: None,
                last_error: None,
                created_at: now,
                updated_at: now,
            },
            Vec::new(),
        );
        id
    }

    /// Queue the publisher a launch would have queued for `post`, at `at`.
    ///
    /// The launch runs in `apps/worker`, so a seeded calendar has no publishers in the queue. Built
    /// with the real `jobs::post_publish`, so the dedupe key under test is the real one.
    ///
    /// # Errors
    ///
    /// Whatever the store answered.
    pub async fn enqueue_publish(
        &self,
        post: PostId,
        at: chrono::DateTime<chrono::Utc>,
    ) -> Result<looptake_core::JobId, looptake_db::DbError> {
        let job = crate::jobs::post_publish(
            looptake_core::JobId::generate(self.entropy.as_ref()),
            self.workspace,
            post,
            Some(at),
            false,
            None,
        );
        self.store.enqueue(self.team, job).await
    }

    /// The usage period every quota counter for "now" is filed under.
    ///
    /// Derived from the harness clock through the same function the handlers use, so it is right on
    /// any day of the month.
    #[must_use]
    pub fn period(&self) -> chrono::NaiveDate {
        crate::routes::common::period_start(self.clock.as_ref())
    }

    /// The seeded team's allowance now.
    pub async fn allowance(&self) -> looptake_core::Allowance {
        crate::routes::common::allowance(&self.state, self.team)
            .await
            .expect("an allowance")
    }

    /// Use up the seeded team's period, for the tests of what a full meter refuses.
    pub async fn drain(&self) {
        let allowance = self.allowance().await;
        let terms = looptake_db::usage::Terms::of(&allowance);
        self.store
            .set_used(self.team, &terms, allowance.budget().unwrap_or(0));
    }

    /// The same harness with billing off, as a self-hosted instance runs.
    #[must_use]
    pub fn with_billing_off(mut self) -> Self {
        self.state.billing = crate::billing::Billing::Off;
        self.app = crate::routes::router(self.state.clone());
        self
    }

    /// Seed one more connected `ViceVox` account on `network` in the seeded workspace, for the
    /// tests that need a team to be at, or past, its connected-account cap.
    ///
    /// Each gets its own `remote_account_id`: two rows sharing it are one account reconnected,
    /// which the cap exempts.
    pub fn connect_extra_account(&self, network: &str, remote: &str) -> AccountId {
        self.connect_extra_account_in(self.workspace, network, remote)
    }

    /// The same, in a named workspace.
    ///
    /// For tests that must tell one brand from another: `bare_workspace` starts with no accounts,
    /// so an account seeded there shows a request reached the right brand.
    pub fn connect_extra_account_in(
        &self,
        workspace: WorkspaceId,
        network: &str,
        remote: &str,
    ) -> AccountId {
        let id = AccountId::generate(self.entropy.as_ref());
        let now = self.state.clock.now();
        self.store
            .put_account(looptake_db::accounts::SocialAccount {
                id,
                workspace_id: workspace,
                vicevox_platform: network.to_owned(),
                remote_account_id: remote.to_owned(),
                handle: format!("@{remote}"),
                display_name: Some(remote.to_owned()),
                avatar_url: None,
                owner_type: looptake_db::OwnerType::Brand,
                influencer_id: None,
                status: AccountStatus::Connected,
                connected_at: now,
                last_error: None,
                created_at: now,
                updated_at: now,
            });
        id
    }

    /// A request carrying the seeded all-scopes key, for the paths that must refuse one.
    pub async fn post_with_full_key(&self, path: &str, body: serde_json::Value) -> Reply {
        self.request_as_key("POST", path, Some(body)).await
    }

    /// Mint a key with exactly these scopes.
    #[must_use]
    pub fn mint_key(&self, scopes: &[Scope]) -> String {
        self.mint_key_in(scopes, crate::crypto::KeyEnvironment::Live)
    }

    /// Mint a key with exactly these scopes, in a named environment.
    ///
    /// `test` lets a scenario prove that an `lt_test_` key reaches no platform.
    #[must_use]
    pub fn mint_key_in(
        &self,
        scopes: &[Scope],
        environment: crate::crypto::KeyEnvironment,
    ) -> String {
        self.mint(scopes, environment, None)
    }

    /// Mint a key narrowed to one workspace.
    ///
    /// The credential an agency is handed, for testing [`crate::extract::Auth::workspace_pin`]
    /// through real routes.
    #[must_use]
    pub fn mint_key_pinned_to(&self, scopes: &[Scope], workspace: WorkspaceId) -> String {
        self.mint(scopes, crate::crypto::KeyEnvironment::Live, Some(workspace))
    }

    fn mint(
        &self,
        scopes: &[Scope],
        environment: crate::crypto::KeyEnvironment,
        workspace_id: Option<WorkspaceId>,
    ) -> String {
        let minted = crate::crypto::mint_api_key(self.entropy.as_ref(), environment);
        self.store.put_api_key(
            looptake_db::api_keys::ApiKeyRecord {
                id: ApiKeyId::generate(self.entropy.as_ref()),
                team_id: self.team,
                name: "Narrow key".to_owned(),
                key_prefix: minted.environment.prefix().to_owned(),
                public_id: minted.public_id.clone(),
                scopes: ScopeSet::new(scopes.iter().copied()),
                workspace_id,
                last_used_at: None,
                expires_at: None,
                revoked_at: None,
                created_by: Some(self.user),
                created_at: self.state.clock.now(),
                admin: false,
            },
            minted.hash.clone(),
        );
        minted.secret
    }

    /// Enrol the owner in TOTP and return the shared secret.
    ///
    /// The recovery codes it issues are [`Self::RECOVERY_CODES`], stored hashed exactly as `POST
    /// /session/totp/verify` stores them, so a test can redeem one.
    pub async fn enrol_totp(&self) -> String {
        let secret = self.totp_secret();
        let sealed = self
            .state
            .sealer
            .seal(
                &secret,
                crate::crypto::SealPurpose::TotpSecret,
                self.entropy.as_ref(),
            )
            .expect("sealed");
        assert!(
            self.store
                .start_totp(self.user, &sealed)
                .await
                .expect("the store answered"),
            "the harness owner already has a confirmed factor; `start_totp` refuses to replace one"
        );
        let hashed: Vec<(uuid::Uuid, String)> = Self::RECOVERY_CODES
            .iter()
            .enumerate()
            .map(|(index, code)| {
                (
                    uuid::Uuid::from_u128(0x_9ec0_de00 + index as u128),
                    crate::crypto::hex(&crate::crypto::digest(code)),
                )
            })
            .collect();
        self.store
            .confirm_totp(self.user, self.state.clock.now(), &hashed)
            .await
            .expect("confirmed");
        secret
    }

    /// The recovery codes [`Self::enrol_totp`] issues, in the format `mint_recovery_codes` uses.
    pub const RECOVERY_CODES: [&'static str; 2] = ["abcdefgh-ijklmnop", "qrstuvwx-yz234567"];

    /// The fixed TOTP secret the harness enrols.
    #[must_use]
    pub fn totp_secret(&self) -> String {
        crate::crypto::base32_encode(b"12345678901234567890")
    }

    /// A valid code for `secret` at the harness clock.
    #[must_use]
    pub fn totp_code(&self, secret: &str) -> String {
        let key = crate::crypto::base32_decode(secret).expect("a base32 secret");
        let step = self.state.clock.now().timestamp() / crate::crypto::TOTP_STEP_SECONDS;
        // The same computation the verifier does, so a test never has to guess at a window.
        code_at(&key, step)
    }

    /// The name this deployment gives the session cookie.
    ///
    /// Read from the extractor's own helper: with `secure_cookies` and no domain the name is
    /// `__Host-looptake_session`, and a hard-coded plain name would never reach the server.
    #[must_use]
    pub fn session_cookie(&self) -> &'static str {
        crate::cookie::session_cookie_name(
            self.state.config.cookie_domain.as_ref(),
            self.state.config.secure_cookies,
        )
    }

    /// The session cookie a response set, if any.
    #[must_use]
    pub fn session_token_from(&self, reply: &Reply) -> Option<String> {
        self.cookie_from(reply, self.session_cookie())
    }

    /// One cookie's value out of a response's `Set-Cookie` headers.
    #[must_use]
    pub fn cookie_from(&self, reply: &Reply, name: &str) -> Option<String> {
        reply
            .headers
            .iter()
            .filter(|(key, _)| key == "set-cookie")
            .find_map(|(_, value)| {
                let (pair, _) = value.split_once(';')?;
                let (key, token) = pair.split_once('=')?;
                (key == name && !token.is_empty()).then(|| token.to_owned())
            })
    }

    // ── driving the router ───────────────────────────────────────────────

    async fn send(&self, request: Request<Body>) -> Reply {
        let response = self
            .app
            .clone()
            .oneshot(request)
            .await
            .expect("the router answers");
        let status = response.status().as_u16();
        let headers = response
            .headers()
            .iter()
            .map(|(name, value)| {
                (
                    name.as_str().to_owned(),
                    value.to_str().unwrap_or_default().to_owned(),
                )
            })
            .collect();
        let bytes = response
            .into_body()
            .collect()
            .await
            .expect("a readable body")
            .to_bytes();
        Reply {
            status,
            headers,
            body: String::from_utf8_lossy(&bytes).into_owned(),
        }
    }

    fn build(
        method: &str,
        path: &str,
        body: Option<serde_json::Value>,
        credential: Option<(&str, &str)>,
        extra: &[(&str, String)],
    ) -> Request<Body> {
        let mut builder = Request::builder().method(method).uri(path);
        if let Some((name, value)) = credential {
            builder = builder.header(name, value);
        }
        for (name, value) in extra {
            builder = builder.header(*name, value.clone());
        }
        match body {
            Some(value) => builder
                .header("content-type", "application/json")
                .body(Body::from(value.to_string()))
                .expect("a request"),
            None => builder.body(Body::empty()).expect("a request"),
        }
    }

    /// A request with the harness's full-scope key.
    pub async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> Reply {
        self.send(Self::build(method, path, body, None, &[])).await
    }

    /// A request carrying the harness key.
    pub async fn request_as_key(
        &self,
        method: &str,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> Reply {
        let header = format!("Bearer {}", self.key);
        self.send(Self::build(
            method,
            path,
            body,
            Some(("authorization", &header)),
            &[],
        ))
        .await
    }

    pub async fn get(&self, path: &str) -> Reply {
        self.request_as_key("GET", path, None).await
    }

    /// A GET with no credential at all.
    ///
    /// For `/go/{slug}`, which a stranger follows with no credential.
    pub async fn get_raw(&self, path: &str) -> Reply {
        self.send(Self::build("GET", path, None, None, &[])).await
    }

    /// A GET with no credential, for a route whose credential is in the path.
    ///
    /// An alias of [`Self::get_raw`] for the external review link, which authenticates with a
    /// signed token in the URL.
    pub async fn get_raw_json(&self, path: &str) -> Reply {
        self.get_raw(path).await
    }

    /// A POST with no credential, for the same reason.
    pub async fn post_raw_json(&self, path: &str, body: serde_json::Value) -> Reply {
        self.send(Self::build("POST", path, Some(body), None, &[]))
            .await
    }

    pub async fn get_as(&self, key: &str, path: &str) -> Reply {
        let header = format!("Bearer {key}");
        self.send(Self::build(
            "GET",
            path,
            None,
            Some(("authorization", &header)),
            &[],
        ))
        .await
    }

    /// A DELETE carrying a named key rather than the harness's own.
    pub async fn delete_as(&self, key: &str, path: &str) -> Reply {
        let header = format!("Bearer {key}");
        self.send(Self::build(
            "DELETE",
            path,
            None,
            Some(("authorization", &header)),
            &[],
        ))
        .await
    }

    pub async fn post(&self, path: &str, body: serde_json::Value) -> Reply {
        self.request_as_key("POST", path, Some(body)).await
    }

    pub async fn post_empty(&self, path: &str) -> Reply {
        self.request_as_key("POST", path, Some(serde_json::json!({})))
            .await
    }

    pub async fn post_as(&self, key: &str, path: &str, body: serde_json::Value) -> Reply {
        let header = format!("Bearer {key}");
        self.send(Self::build(
            "POST",
            path,
            Some(body),
            Some(("authorization", &header)),
            &[],
        ))
        .await
    }

    pub async fn patch(&self, path: &str, body: serde_json::Value) -> Reply {
        self.request_as_key("PATCH", path, Some(body)).await
    }

    /// A PATCH carrying a named key rather than the harness's own.
    ///
    /// A scope refusal needs a key that lacks the scope; the harness key holds every one.
    pub async fn patch_as(&self, key: &str, path: &str, body: serde_json::Value) -> Reply {
        let header = format!("Bearer {key}");
        self.send(Self::build(
            "PATCH",
            path,
            Some(body),
            Some(("authorization", &header)),
            &[],
        ))
        .await
    }

    pub async fn delete(&self, path: &str) -> Reply {
        self.request_as_key("DELETE", path, None).await
    }

    /// A POST with an `Idempotency-Key`.
    pub async fn post_with_key(&self, path: &str, body: serde_json::Value, key: &str) -> Reply {
        let header = format!("Bearer {}", self.key);
        self.send(Self::build(
            "POST",
            path,
            Some(body),
            Some(("authorization", &header)),
            &[("idempotency-key", key.to_owned())],
        ))
        .await
    }

    /// A session POST with an `Idempotency-Key`.
    pub async fn post_session_with_key(
        &self,
        path: &str,
        body: serde_json::Value,
        key: &str,
    ) -> Reply {
        let cookie = format!("{}={}", self.session_cookie(), self.session);
        self.send(Self::build(
            "POST",
            path,
            Some(body),
            Some(("cookie", &cookie)),
            &[("idempotency-key", key.to_owned())],
        ))
        .await
    }

    /// `POST /api/billing/webhook` with a raw body, signed with [`TEST_WEBHOOK_SECRET`] at the
    /// harness clock unless `signature` is given.
    pub async fn post_stripe(&self, body: &str, signature: Option<String>) -> Reply {
        let now = self.clock.now().timestamp();
        let signature = signature.unwrap_or_else(|| {
            format!(
                "t={now},v1={}",
                crate::billing::sign(body.as_bytes(), now, TEST_WEBHOOK_SECRET.as_bytes())
            )
        });
        let request = Request::builder()
            .method("POST")
            .uri("/api/billing/webhook")
            .header("content-type", "application/json")
            .header("stripe-signature", signature)
            .body(Body::from(body.to_owned()))
            .expect("a request");
        self.send(request).await
    }

    /// `POST /api/billing/crypto-webhook` with a raw body, signed with [`TEST_IPN_SECRET`] at the
    /// harness clock unless `signature` is given.
    pub async fn post_crypto(&self, body: &str, signature: Option<String>) -> Reply {
        let now = self.clock.now().timestamp();
        let signature = signature.unwrap_or_else(|| {
            let mac = crate::billing::sign(body.as_bytes(), now, TEST_IPN_SECRET.as_bytes());
            format!("v1={mac}")
        });
        let request = Request::builder()
            .method("POST")
            .uri("/api/billing/crypto-webhook")
            .header("content-type", "application/json")
            .header("x-turmite-timestamp", now.to_string())
            .header("x-turmite-signature", signature)
            .body(Body::from(body.to_owned()))
            .expect("a request");
        self.send(request).await
    }

    /// A request with no credential at all.
    pub async fn post_anonymous(&self, path: &str, body: serde_json::Value) -> Reply {
        self.send(Self::build("POST", path, Some(body), None, &[]))
            .await
    }

    /// A request with a raw body and the caller's headers only, for the OAuth endpoints, which
    /// take form bodies.
    pub async fn request_raw(
        &self,
        method: &str,
        path: &str,
        body: &str,
        headers: &[(&str, String)],
    ) -> Reply {
        let mut builder = Request::builder().method(method).uri(path);
        for (name, value) in headers {
            builder = builder.header(*name, value.clone());
        }
        self.send(
            builder
                .body(Body::from(body.to_owned()))
                .expect("a request"),
        )
        .await
    }

    /// Rebuild the router after a test changed [`Self::state`].
    pub fn rebuild(&mut self) {
        self.app = crate::routes::router(self.state.clone());
    }

    /// A request from a named address, with the method the caller chooses and no body.
    ///
    /// For the per-IP limits: `Group::Auth` and `Group::Tools` count per address, so a
    /// routing-table walk from one address would hit a 429. Each probe gets its own address.
    pub async fn request_from_ip(&self, address: &str, method: &str, path: &str) -> Reply {
        self.send(Self::build(
            method,
            path,
            None,
            None,
            &[("x-forwarded-for", address.to_owned())],
        ))
        .await
    }

    /// A request from a named address, for the per-IP limits.
    pub async fn post_from_ip(&self, address: &str, path: &str, body: serde_json::Value) -> Reply {
        self.send(Self::build(
            "POST",
            path,
            Some(body),
            None,
            &[("x-forwarded-for", address.to_owned())],
        ))
        .await
    }

    /// A request from a named address carrying a credential header of the caller's choosing.
    ///
    /// A credential-stuffing run: one address, a different junk credential each attempt.
    pub async fn post_from_ip_with(
        &self,
        address: &str,
        credential: (&str, &str),
        path: &str,
        body: serde_json::Value,
    ) -> Reply {
        self.send(Self::build(
            "POST",
            path,
            Some(body),
            Some(credential),
            &[("x-forwarded-for", address.to_owned())],
        ))
        .await
    }

    pub async fn get_as_session(&self, token: &str, path: &str) -> Reply {
        let cookie = format!("{}={token}", self.session_cookie());
        self.send(Self::build(
            "GET",
            path,
            None,
            Some(("cookie", &cookie)),
            &[],
        ))
        .await
    }

    pub async fn post_as_session(&self, token: &str, path: &str, body: serde_json::Value) -> Reply {
        let cookie = format!("{}={token}", self.session_cookie());
        self.send(Self::build(
            "POST",
            path,
            Some(body),
            Some(("cookie", &cookie)),
            &[],
        ))
        .await
    }

    pub async fn patch_as_session(
        &self,
        token: &str,
        path: &str,
        body: serde_json::Value,
    ) -> Reply {
        let cookie = format!("{}={token}", self.session_cookie());
        self.send(Self::build(
            "PATCH",
            path,
            Some(body),
            Some(("cookie", &cookie)),
            &[],
        ))
        .await
    }

    pub async fn put_as_session(&self, token: &str, path: &str, body: serde_json::Value) -> Reply {
        let cookie = format!("{}={token}", self.session_cookie());
        self.send(Self::build(
            "PUT",
            path,
            Some(body),
            Some(("cookie", &cookie)),
            &[],
        ))
        .await
    }

    /// A GET with any extra headers and no credential of the harness's own.
    pub async fn request_with(
        &self,
        method: &str,
        path: &str,
        body: Option<serde_json::Value>,
        headers: &[(&str, String)],
    ) -> Reply {
        self.send(Self::build(method, path, body, None, headers))
            .await
    }

    pub async fn delete_as_session(&self, token: &str, path: &str) -> Reply {
        let cookie = format!("{}={token}", self.session_cookie());
        self.send(Self::build(
            "DELETE",
            path,
            None,
            Some(("cookie", &cookie)),
            &[],
        ))
        .await
    }

    /// A DELETE that carries a body.
    ///
    /// Closing an account re-authenticates, so the password travels in the body, not in a path or
    /// header that a proxy log could keep.
    pub async fn delete_as_session_with(
        &self,
        token: &str,
        path: &str,
        body: serde_json::Value,
    ) -> Reply {
        let cookie = format!("{}={token}", self.session_cookie());
        self.send(Self::build(
            "DELETE",
            path,
            Some(body),
            Some(("cookie", &cookie)),
            &[],
        ))
        .await
    }

    /// Swap the generation port and rebuild the router.
    ///
    /// The router captures the state it was built with, so setting `state.suggester` afterwards
    /// would change nothing. Used by the brand-safety tests.
    #[must_use]
    pub fn with_suggester(mut self, suggester: Arc<dyn crate::ports::Suggester>) -> Self {
        self.state.suggester = suggester;
        self.app = crate::routes::router(self.state.clone());
        self
    }

    /// Point `ViceVox` and its authorization server at `base`, a mock, and rebuild the router.
    #[must_use]
    pub fn with_vicevox(mut self, base: &str) -> Self {
        let clock = Arc::clone(&self.clock) as Arc<dyn looptake_core::Clock>;
        self.state.connector = Arc::new(vicevox_connector(
            base,
            &[7_u8; APP_KEY_BYTES],
            Arc::clone(&clock),
            Arc::clone(&self.state.entropy),
        ));
        self.state.vicevox =
            Arc::new(looptake_providers::ViceVox::at(base, clock).expect("a ViceVox client"));
        self.app = crate::routes::router(self.state.clone());
        self
    }

    /// Swap the Lab's model and rebuild the router.
    #[must_use]
    pub fn with_chat(mut self, chat: Arc<dyn looptake_providers::ChatProvider>) -> Self {
        self.state.chat = chat;
        self.app = crate::routes::router(self.state.clone());
        self
    }

    /// A GET carrying several cookies at once, for the OAuth callback.
    pub async fn get_with_cookies(&self, path: &str, cookies: &[(&str, &str)]) -> Reply {
        let header = cookies
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect::<Vec<_>>()
            .join("; ");
        self.send(Self::build(
            "GET",
            path,
            None,
            Some(("cookie", &header)),
            &[],
        ))
        .await
    }
}

/// One HOTP value, duplicated from `crate::crypto` because that one is private.
fn code_at(key: &[u8], counter: i64) -> String {
    use hmac::Mac as _;
    type HmacSha1 = hmac::Hmac<sha1::Sha1>;

    let mut mac = <HmacSha1 as hmac::KeyInit>::new_from_slice(key).expect("any key length");
    mac.update(&counter.to_be_bytes());
    let tag = mac.finalize().into_bytes();
    let offset = usize::from(tag[tag.len() - 1] & 0x0f);
    let binary = (u32::from(tag[offset]) & 0x7f) << 24
        | (u32::from(tag[offset + 1])) << 16
        | (u32::from(tag[offset + 2])) << 8
        | (u32::from(tag[offset + 3]));
    format!("{:06}", binary % 1_000_000)
}

fn build_state(
    store: &Arc<MemoryStore>,
    storage: &Arc<looptake_storage::MemoryStore>,
    clock: &Arc<FixedClock>,
    entropy: &Arc<SeededEntropy>,
    stripe: &Arc<crate::billing::FakeStripe>,
    turmite: &Arc<crate::billing::FakeTurmite>,
) -> AppState {
    let app_key = vec![7_u8; APP_KEY_BYTES];
    AppState {
        store: Arc::clone(store) as Arc<dyn crate::store::Store>,
        clock: Arc::clone(clock) as Arc<dyn looptake_core::Clock>,
        entropy: Arc::clone(entropy) as Arc<dyn looptake_core::Entropy>,
        sealer: crate::crypto::Sealer::new(&app_key),
        connector: Arc::new(vicevox_connector(
            UNREACHABLE_VICEVOX,
            &app_key,
            Arc::clone(clock) as Arc<dyn looptake_core::Clock>,
            Arc::clone(entropy) as Arc<dyn looptake_core::Entropy>,
        )),
        vicevox: Arc::new(
            looptake_providers::ViceVox::at(
                UNREACHABLE_VICEVOX,
                Arc::clone(clock) as Arc<dyn looptake_core::Clock>,
            )
            .expect("a ViceVox client"),
        ),
        suggester: Arc::new(crate::ports::FakeSuggester::default()),
        chat: Arc::new(looptake_providers::FakeChatProvider::new()),
        router: Arc::new(looptake_providers::Router::new(Arc::new(
            looptake_providers::gateway::FakeFactory::new(),
        ))),
        extractor: Arc::new(crate::ports::FakeAudioExtractor::default()),
        // The same store the harness holds, so a test can complete a presigned upload through the
        // URL the API minted.
        storage: Arc::clone(storage) as Arc<dyn looptake_storage::ObjectStore>,
        limiter: Arc::new(crate::ratelimit::Limiter::new(
            Arc::clone(clock) as Arc<dyn looptake_core::Clock>
        )),
        client_metadata: Arc::new(crate::oauth::FakeClientMetadata::default()),
        pages: Arc::new(crate::pages::FakePages::default()),
        config: Arc::new(Settings {
            public_url: "https://looptake.test".to_owned(),
            api_base: "https://looptake.test/api/v1".to_owned(),
            cookie_domain: None,
            secure_cookies: true,
            allowed_origins: vec!["https://looptake.test".to_owned()],
            admin_emails: vec![PLATFORM_ADMIN_EMAIL.to_owned()],
            mail: true,
        }),
        billing: crate::billing::Billing::Stripe(
            crate::billing::Stripe::new(
                Arc::clone(stripe) as Arc<dyn crate::billing::StripeApi>,
                TEST_WEBHOOK_SECRET.to_owned(),
            )
            .with_crypto(Some(crate::billing::Crypto::new(
                Arc::clone(turmite) as Arc<dyn crate::billing::TurmiteApi>,
                TEST_IPN_SECRET.to_owned(),
            ))),
        ),
    }
}

/// The `ViceVox` key the seeded team connection holds.
pub const FIXTURE_VICEVOX_KEY: &str = "btk1_fixture";

/// Where the harness's `ViceVox` lives until a test points it at a mock: nowhere a request reaches.
pub const UNREACHABLE_VICEVOX: &str = "http://127.0.0.1:9";

/// A `ViceVox` connector whose authorization server is at `base`, sealing under `app_key`.
#[must_use]
pub fn vicevox_connector(
    base: &str,
    app_key: &[u8],
    clock: Arc<dyn looptake_core::Clock>,
    entropy: Arc<dyn looptake_core::Entropy>,
) -> looptake_providers::Connector {
    looptake_providers::Connector::new(
        looptake_providers::ViceVoxOAuth::at(base).expect("an OAuth client"),
        looptake_providers::TokenVault::from_master_secret(app_key).expect("a vault"),
        clock,
        entropy,
    )
}

/// The secret the harness's crypto webhooks are signed with.
pub const TEST_IPN_SECRET: &str = "ipn_test";

/// The Stripe webhook secret the harness is configured with.
pub const TEST_WEBHOOK_SECRET: &str = "whsec_test";

fn brand_context(
    workspace: WorkspaceId,
    now: chrono::DateTime<chrono::Utc>,
) -> looptake_core::BrandContext {
    looptake_core::BrandContext {
        workspace_id: workspace,
        identity: "Inventory forecasting for independent retailers.".to_owned(),
        audience: "Owner-operators running one to five shops.".to_owned(),
        tone: "Direct, numerate, no jargon.".to_owned(),
        value_props: vec![
            "Stops dead stock".to_owned(),
            "Reorders before the shelf empties".to_owned(),
        ],
        content_angles: vec![looptake_core::ContentAngle {
            title: "The cost of one stockout".to_owned(),
            premise: "One stockout costs more than a year of forecasting.".to_owned(),
            proof: "A lost customer is worth more than a lost sale.".to_owned(),
            audience_pain: "Shelves empty before the reorder lands.".to_owned(),
        }],
        keywords: vec!["inventory forecasting".to_owned()],
        competitors: vec!["Inventory Planner".to_owned()],
        palette: Palette {
            bg: GROUND_COLOR.to_owned(),
            fg: "#f4f1ea".to_owned(),
            accent: "#0b3d2e".to_owned(),
        },
        logo_url: None,
        source_url: "https://northwind.example".to_owned(),
        refreshed_at: now - chrono::Duration::days(3),
    }
}

fn sample_cadence() -> Cadence {
    Cadence {
        posts_per_day: 1,
        days: 30,
        start_date: chrono::NaiveDate::from_ymd_opt(2026, 9, 1).expect("a date"),
        times: vec![chrono::NaiveTime::from_hms_opt(15, 0, 0).expect("a time")],
        timezone: chrono_tz::Europe::Lisbon,
    }
}

/// A deck composed by the real composer, so a fixture cannot be one the renderer would refuse.
pub(crate) fn sample_deck() -> looptake_core::Deck {
    looptake_agent::compose(
        Format::WallOfText,
        &Palette::default(),
        "One stockout costs more than a year of forecasting",
        &[
            looptake_agent::Line::new("The cost", "One stockout costs more than the fix."),
            looptake_agent::Line::new("The fix", "Three numbers, one reorder point."),
        ],
        None,
        None,
    )
    .expect("the composer produces a valid deck")
}

/// Read a content row back out so a near-copy can be seeded from it.
fn clone_content(store: &MemoryStore, id: ContentId) -> looptake_db::content::Content {
    store.content_row(id).expect("a seeded content row")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_harness_builds_and_the_health_probe_answers() {
        let harness = Harness::new().await;
        let reply = harness.request("GET", "/health", None).await;
        assert_eq!(reply.status, axum::http::StatusCode::OK.as_u16());
        assert_eq!(reply.text(), "ok");
    }

    #[tokio::test]
    async fn an_unrouted_path_answers_in_the_published_error_shape() {
        let harness = Harness::new().await;
        let reply = harness.request("GET", "/api/v1/nope", None).await;
        assert_eq!(reply.status, 404);
        assert_eq!(reply.error_type().as_deref(), Some("not_found"));
        assert_eq!(reply.body()["success"], serde_json::json!(false));
    }

    #[tokio::test]
    async fn every_response_carries_a_request_id() {
        let harness = Harness::new().await;
        let reply = harness.get("/api/v1/me").await;
        assert!(reply.header("x-request-id").is_some());
    }

    #[tokio::test]
    async fn a_client_supplied_request_id_is_echoed() {
        let harness = Harness::new().await;
        let header = format!("Bearer {}", harness.key);
        let request = Harness::build(
            "GET",
            "/api/v1/me",
            None,
            Some(("authorization", &header)),
            &[("x-request-id", "trace-abc-123".to_owned())],
        );
        let reply = harness.send(request).await;
        assert_eq!(
            reply.header("x-request-id").as_deref(),
            Some("trace-abc-123")
        );
    }

    #[tokio::test]
    async fn every_answer_carries_the_rate_limit_headers() {
        let harness = Harness::new().await;
        let reply = harness.get("/api/v1/me").await;
        assert_eq!(reply.header("x-ratelimit-limit").as_deref(), Some("600"));
        assert!(reply.header("x-ratelimit-remaining").is_some());
        assert!(reply.header("x-ratelimit-reset").is_some());
        // Only a refusal carries `Retry-After`.
        assert!(reply.header("retry-after").is_none());
    }
}
