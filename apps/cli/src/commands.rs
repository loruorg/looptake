//! The command tree, and the one table that says which endpoint each command calls.
//!
//! Arguments are Rust fields: `scheduled_time` is `--scheduled-time` (clap kebab-case) and
//! `scheduledTime` on the wire (serde camelCase), so the two spellings cannot diverge.
//! [`COMMAND_ROWS`] maps each command to its endpoint; `parity.rs` checks both against the
//! registry. Booleans need an `=` (`--mention-business=false`), as in the npm CLI.

use clap::builder::BoolishValueParser;
use clap::{Args, Parser, Subcommand};
use looptake_core::{ConsentAction, Platform, SubjectKind};
use serde::Serialize;
use serde_json::Value;

use crate::exit::CliError;
use crate::http::encode_path_segment;
use crate::spec::Endpoint;
use crate::values::{
    ADVISE_KINDS, ANALYTICS_SORTS, ANALYTICS_WINDOWS, ASSET_KINDS, ASSET_SOURCES, DIRECTOR_KINDS,
    IMPORT_SCHEDULE_MODES, InputSource, JsonSource, LAB_MODES, LAB_PRESETS, LAB_RUN_KINDS,
    MODEL_KINDS, OWNER_TYPES, PHOTO_ELEMENT_KINDS, PROMPT_ELEMENT_KINDS, PROVIDER_SCOPES,
    REFRAME_FITS, RESOLVE_KINDS, SCHEDULE_MODES, SORT_ORDERS, TextSource, UPLOAD_TYPES,
    WEBHOOK_EVENTS, approval_filter_values, artefact_kind_values, consent_action_values,
    element_kind_values, element_view_values, format_values, generation_status_values,
    language_tags, model_role_values, network_values, object_from, one_of, post_status_values,
    production_templates, provider_kind_values, subject_kind_values, trend_kind_values,
};
use crate::wait::WaitKind;

/// The value parser every boolean argument uses: `true/false`, `yes/no`, `y/n`, `on/off`, `1/0`.
///
/// Exactly the npm CLI's set; named once so no flag drifts from it.
macro_rules! boolish {
    () => {
        BoolishValueParser::new()
    };
}

// ─────────────────────────── the root ───────────────────────────

/// Looptake: turn a website into a daily short-form video engine.
#[derive(Debug, Clone, Parser)]
#[command(
    name = "looptake",
    bin_name = "looptake",
    disable_version_flag = true,
    arg_required_else_help = true,
    propagate_version = false,
    max_term_width = 100
)]
pub struct Cli {
    #[command(flatten)]
    pub global: Global,

    #[command(subcommand)]
    pub command: Option<Command>,
}

/// Options every command carries, declared once so `--json` means the same thing everywhere.
#[derive(Debug, Clone, Args)]
pub struct Global {
    /// Print only the API envelope on stdout. Every human line moves to stderr.
    #[arg(long, global = true, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    pub json: Option<bool>,

    /// API key for this call. Beats `LOOPTAKE_API_KEY` and the stored login.
    #[arg(long, global = true)]
    pub key: Option<String>,

    /// API base URL. Beats `LOOPTAKE_API_BASE` and the stored value.
    #[arg(long, global = true)]
    pub base: Option<String>,

    /// Seconds a single HTTP request may take before it is abandoned.
    #[arg(long, global = true, value_name = "SECONDS")]
    pub request_timeout: Option<f64>,

    /// Retries for a repeatable request after a 429, a 5xx or a dropped connection.
    #[arg(long, global = true, value_parser = clap::value_parser!(u32).range(0..=10))]
    pub retries: Option<u32>,

    /// Print the request that would be sent, including the derived Idempotency-Key, and send
    /// nothing.
    #[arg(long, global = true, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    pub dry_run: Option<bool>,

    /// Suppress progress and notes on stderr. Errors still print.
    #[arg(long, short = 'q', global = true, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    pub quiet: Option<bool>,

    /// Log every request, retry and rate-limit header on stderr.
    #[arg(long, global = true, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    pub verbose: Option<bool>,

    /// Colour human output. Off by default when stdout is not a terminal, or when `NO_COLOR`
    /// is set.
    #[arg(long, global = true, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    pub color: Option<bool>,

    /// Print the version and exit.
    #[arg(long = "version", short = 'v', short_alias = 'V', global = true, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    pub version: Option<bool>,
}

/// Only registered on commands that can actually poll, so `--wait` never silently does nothing.
#[derive(Debug, Clone, Args)]
pub struct WaitArgs {
    /// Poll until the job reaches a terminal state, then print the final resource.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    pub wait: Option<bool>,

    /// Seconds --wait may spend before giving up with exit code 9.
    #[arg(long, value_name = "SECONDS")]
    pub timeout: Option<f64>,

    /// Seconds between the first two polls. Backs off from there, capped at 15s.
    #[arg(long, value_name = "SECONDS")]
    pub poll_interval: Option<f64>,
}

impl WaitArgs {
    /// Whether the caller asked to wait.
    #[must_use]
    pub fn wanted(&self) -> bool {
        self.wait.unwrap_or(false)
    }
}

/// Only on POSTs the registry marks idempotent, which is exactly where the header is honoured.
#[derive(Debug, Clone, Args)]
pub struct IdempotencyArgs {
    /// Override the key derived from the command. Use a fresh one to deliberately create a
    /// second thing.
    #[arg(long)]
    pub idempotency_key: Option<String>,
}

/// A path parameter: positional, or the same value as `--id`.
#[derive(Debug, Clone, Args)]
pub struct PathId {
    /// The resource id, as it appears in its own URL.
    #[arg(value_name = "ID")]
    id: Option<String>,

    /// The same id, for callers who would rather name it.
    #[arg(long = "id", value_name = "ID", conflicts_with = "id")]
    id_flag: Option<String>,
}

impl PathId {
    /// The id, or a usage error that shows the shape of the command.
    pub fn require(&self, usage: &str) -> Result<&str, CliError> {
        self.id
            .as_deref()
            .or(self.id_flag.as_deref())
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                CliError::usage("missing <id>").with_hint(format!("Usage: looptake {usage} <id>"))
            })
    }
}

/// `page` and `limit`, on every paginated read.
#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pagination {
    /// One-based page number.
    #[arg(long, value_parser = clap::value_parser!(i64).range(1..))]
    page: Option<i64>,

    /// Items per page, 1 to 100.
    #[arg(long, value_parser = clap::value_parser!(i64).range(1..=100))]
    limit: Option<i64>,
}

/// The workspace a call acts in.
#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceArg {
    /// The workspace to act in. Defaults to the team's default workspace.
    #[arg(long, visible_aliases = ["workspace", "ws"])]
    workspace_id: Option<String>,
}

/// `--vicevox acc_1 --vicevox acc_2` instead of `--selected-accounts '{"vicevox":["acc_1",…]}'`.
#[derive(Debug, Clone, Args)]
pub struct PlatformAccounts {
    /// Add a ViceVox account id to selectedAccounts. Repeatable.
    #[arg(long, value_delimiter = ',', value_name = "ACCOUNT_ID")]
    vicevox: Option<Vec<String>>,
}

impl PlatformAccounts {
    /// Merge `--vicevox` into whatever `--selected-accounts` already holds.
    fn merge_into(&self, target: &mut Option<JsonSource>) {
        let Some(ids) = self.vicevox.as_deref().filter(|ids| !ids.is_empty()) else {
            return;
        };
        target
            .get_or_insert_with(JsonSource::default)
            .merge_string_list(Platform::ViceVox.as_str(), ids);
    }
}

// ─────────────────────────── the commands ───────────────────────────

/// Every command, in the order `--help` lists them.
#[derive(Debug, Clone, Subcommand)]
pub enum Command {
    /// Store, introspect and remove the key for this machine.
    ///
    /// `whoami` is the same call as the top-level `whoami`.
    #[command(subcommand, subcommand_required = true, arg_required_else_help = true)]
    Auth(AuthCmd),

    /// Show the team, plan, usage and scopes this key carries.
    Whoami,

    /// Show the plan and this period's usage in credits.
    Usage,

    /// Invoices, and top-up receipts from before plans.
    #[command(subcommand, subcommand_required = true, arg_required_else_help = true)]
    Billing(BillingCmd),

    /// Brands. One workspace is one website.
    #[command(subcommand, subcommand_required = true, arg_required_else_help = true)]
    Workspaces(WorkspacesCmd),

    /// Connected accounts and their networks.
    #[command(subcommand, subcommand_required = true, arg_required_else_help = true)]
    Accounts(AccountsCmd),

    /// Make a finished video from one sentence. No brand profile needed.
    Create(CreateArgs),

    /// Remix a viral video onto your topic: same structure, new video.
    Remix(RemixArgs),

    /// Re-render a ready video from edited scenes, hook first. No AI rewrite.
    Edit(EditArgs),

    /// Cut a long video into scored 9:16 clips. Uses the plan per minute of source.
    Clip(ClipArgs),

    /// Make up to 100 videos from a CSV file.
    Bulk(BulkArgs),

    /// Read a bulk batch's progress.
    BulkStatus(PathWaitArgs),

    /// Generate suggestions from the workspace's brand context.
    Generate(GenerateArgs),

    /// Suggestions: list, read, accept, and create A/B hook variants.
    #[command(subcommand, subcommand_required = true, arg_required_else_help = true)]
    Generations(GenerationsCmd),

    /// Posts: create, schedule, read and cancel.
    #[command(subcommand, subcommand_required = true, arg_required_else_help = true)]
    Posts(PostsCmd),

    /// Everything scheduled in a date range.
    Calendar(CalendarArgs),

    /// Automations: a cadence that generates and publishes on its own.
    #[command(subcommand, subcommand_required = true, arg_required_else_help = true)]
    Automations(AutomationsCmd),

    /// AI influencers and the videos they front.
    #[command(subcommand, subcommand_required = true, arg_required_else_help = true)]
    Influencers(InfluencersCmd),

    /// One rendered influencer video, and the endpoint to poll it on.
    #[command(subcommand, subcommand_required = true, arg_required_else_help = true)]
    Videos(VideosCmd),

    /// Reusable media: clips, images, audio and fonts.
    #[command(subcommand, subcommand_required = true, arg_required_else_help = true)]
    Assets(AssetsCmd),

    /// Content: render status, download, and the fourteen studio renders.
    #[command(subcommand, subcommand_required = true, arg_required_else_help = true)]
    Content(ContentCmd),

    /// The daily trend library.
    Trends(TrendsArgs),

    /// Performance, by window and by post.
    #[command(subcommand, subcommand_required = true, arg_required_else_help = true)]
    Analytics(AnalyticsCmd),

    /// Webhook endpoints for post and content events.
    #[command(subcommand, subcommand_required = true, arg_required_else_help = true)]
    Webhooks(WebhooksCmd),

    /// The AI providers models run on: keys, route order, default models, added models.
    #[command(subcommand, subcommand_required = true, arg_required_else_help = true)]
    Providers(ProvidersCmd),

    /// The model catalog and its prices.
    #[command(subcommand, subcommand_required = true, arg_required_else_help = true)]
    Models(ModelsCmd),

    /// Run prompts on any catalog model, billed from the provider's receipt.
    #[command(subcommand, subcommand_required = true, arg_required_else_help = true)]
    Lab(LabCmd),

    /// Saved looks added to every prompt.
    #[command(subcommand, subcommand_required = true, arg_required_else_help = true)]
    Looks(LooksCmd),

    /// One-click apps and effects, and the camera moves and Director controls.
    #[command(subcommand, subcommand_required = true, arg_required_else_help = true)]
    Apps(AppsCmd),

    /// Characters, locations, props, products, outfits, voices and styles a prompt calls with
    /// @handle.
    #[command(subcommand, subcommand_required = true, arg_required_else_help = true)]
    Elements(ElementsCmd),

    /// Multi-scene videos: script, cast, storyboard, shots, sound, edit, render, review and post.
    #[command(subcommand, subcommand_required = true, arg_required_else_help = true)]
    Productions(ProductionsCmd),

    /// Series: productions that share a bible.
    #[command(subcommand, subcommand_required = true, arg_required_else_help = true)]
    Series(SeriesCmd),

    /// A workspace's brand kit: caption look, font, logo, outro, watermark and voice.
    #[command(
        name = "brand-kit",
        subcommand,
        subcommand_required = true,
        arg_required_else_help = true
    )]
    BrandKit(BrandKitCmd),

    /// Brand context: re-derive it from the website.
    #[command(subcommand, subcommand_required = true, arg_required_else_help = true)]
    Brand(BrandCmd),

    /// Print the plans, the credit table and the limits.
    ///
    /// Answered locally and without a key. `apps/web` pricing data is generated from it.
    #[command(alias = "plans")]
    Pricing,

    /// Print the version.
    Version,
}

// ── auth ──

/// `looptake auth login|logout|whoami`
#[derive(Debug, Clone, Subcommand)]
pub enum AuthCmd {
    /// Store an API key for this machine.
    Login(AuthLoginArgs),
    /// Forget the stored API key.
    Logout,
    /// Show the team, plan, usage and scopes this key carries.
    Whoami,
}

/// `looptake auth login --key lt_live_…`
///
/// No prompt: this binary cannot turn off terminal echo, so the key comes only from sources
/// that do not echo.
#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthLoginArgs {
    /// The key to store. Falls back to `LOOPTAKE_API_KEY`, then to stdin.
    #[arg(long)]
    pub key: Option<String>,

    /// Store the key without checking it against GET /me first.
    #[arg(long)]
    pub force: bool,
}

// ── workspaces ──

#[derive(Debug, Clone, Subcommand)]
pub enum BillingCmd {
    /// List invoices and old top-up receipts.
    Invoices,
}

#[derive(Debug, Clone, Subcommand)]
pub enum WorkspacesCmd {
    /// List the workspaces this key can see.
    List,

    /// Create a workspace and derive its brand context from the website.
    Create(WorkspacesCreateArgs),

    /// Read one workspace, including its brand context.
    Get(PathOnlyArgs),

    /// Correct a workspace's name, handle, site, logo or timezone.
    Update(WorkspacesUpdateArgs),

    /// Stop a workspace without losing it. Scheduled posts are withheld, not cancelled.
    Archive(PathOnlyArgs),

    /// Resume an archived workspace, and everything withheld with it.
    Restore(PathOnlyArgs),

    /// Make this the workspace a call that omits --workspace-id lands in.
    ///
    /// Named `default`, the noun the API path uses.
    #[command(name = "default")]
    SetDefault(PathOnlyArgs),
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspacesCreateArgs {
    /// The brand's name.
    #[arg(long)]
    name: String,

    /// The website Looptake reads to derive the brand context.
    #[arg(long)]
    website_url: Option<String>,

    /// A logo to burn into renders.
    #[arg(long)]
    logo_url: Option<String>,
}

#[derive(Debug, Clone, Args)]
pub struct WorkspacesUpdateArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    body: WorkspacesUpdateBody,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspacesUpdateBody {
    /// A new display name for the brand.
    #[arg(long)]
    name: Option<String>,

    /// A new URL handle, unique within the team.
    #[arg(long)]
    slug: Option<String>,

    /// A new website. Pass an empty string to clear it.
    #[arg(long)]
    website_url: Option<String>,

    /// A new logo. Pass an empty string to clear it.
    #[arg(long)]
    logo_url: Option<String>,

    /// The IANA zone everything scheduled in this workspace is interpreted in.
    #[arg(long)]
    timezone: Option<String>,
}

/// A command whose only argument is the id in its path.
#[derive(Debug, Clone, Args)]
pub struct PathOnlyArgs {
    #[command(flatten)]
    path: PathId,
}

/// A path id plus the wait flags.
#[derive(Debug, Clone, Args)]
pub struct PathWaitArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    wait: WaitArgs,
}

/// A path id, the wait flags and an idempotency override.
#[derive(Debug, Clone, Args)]
pub struct PathIdempotentArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    idempotency: IdempotencyArgs,
}

// ── brand kit ──

#[derive(Debug, Clone, Subcommand)]
pub enum BrandKitCmd {
    /// Read a workspace's brand kit.
    Get(PathOnlyArgs),

    /// Change a workspace's brand kit. Flags you leave out keep their value.
    Update(Box<BrandKitUpdateArgs>),

    /// Remove the kit, so renders use the house look.
    Reset(PathOnlyArgs),
}

#[derive(Debug, Clone, Args)]
pub struct BrandKitUpdateArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    body: BrandKitUpdateBody,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrandKitUpdateBody {
    /// An image asset in this workspace, used by the outro and the watermark.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    logo_asset_id: Option<String>,

    /// Brand colour, #rrggbb.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    primary_color: Option<String>,

    /// Second brand colour, #rrggbb.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    secondary_color: Option<String>,

    /// Outro text colour, #rrggbb.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    text_color: Option<String>,

    /// display, body or mono.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    font: Option<String>,

    /// The voice used when a request names none.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    voice_id: Option<String>,

    /// Caption look as JSON, @file.json or @- for stdin: preset, fill, stroke, highlight, position.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    captions: Option<JsonSource>,

    /// The end card as JSON, @file.json or @- for stdin: {"text": "...", "logo": true}.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    outro: Option<JsonSource>,

    /// Draw the logo or the workspace name in the corner.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    watermark: Option<bool>,
}

// ── accounts ──

#[derive(Debug, Clone, Subcommand)]
pub enum AccountsCmd {
    /// List connected accounts.
    List(AccountsListArgs),
    /// Show the team's ViceVox connection.
    Vicevox,
    /// Connect the team to ViceVox with a ViceVox API key.
    VicevoxKey(VicevoxKeyArgs),
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VicevoxKeyArgs {
    /// A ViceVox API key that may read accounts, upload media and post.
    #[arg(long)]
    vicevox_key: String,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountsListArgs {
    /// Brand accounts or influencer accounts.
    #[arg(long, value_parser = one_of(OWNER_TYPES))]
    owner_type: Option<String>,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

// ── generations ──

/// `looptake generate --count 3 --format walloftext`
#[derive(Debug, Clone, Args)]
pub struct GenerateArgs {
    #[command(flatten)]
    body: GenerateBody,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerateBody {
    /// How many suggestions to generate, 1 to 10.
    #[arg(long, value_parser = clap::value_parser!(i64).range(1..=10))]
    count: Option<i64>,

    /// Force one format instead of letting the pipeline choose.
    #[arg(long, value_parser = format_values())]
    format: Option<String>,

    /// A steer for this batch: a launch, a season, an angle.
    #[arg(long)]
    prompt: Option<String>,

    /// Generate for an AI influencer rather than the brand.
    #[arg(long, visible_alias = "influencer")]
    influencer_id: Option<String>,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Args)]
pub struct CreateArgs {
    #[command(flatten)]
    body: CreateBody,

    #[command(flatten)]
    wait: WaitArgs,

    #[command(flatten)]
    idempotency: IdempotencyArgs,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateBody {
    /// The video, in one sentence. Up to 600 characters.
    #[arg(value_name = "PROMPT")]
    prompt: String,

    /// Target length.
    #[arg(long, value_parser = ["15s", "30s", "60s"])]
    #[serde(skip_serializing_if = "Option::is_none")]
    length: Option<String>,

    /// A deck format, or `auto` to let the agent pick.
    #[arg(long, value_parser = [
        "auto", "walloftext", "slideshow", "greenscreen", "listicle", "ranking", "splitscreen",
        "askmeanything", "statvideo", "fadein",
    ])]
    #[serde(skip_serializing_if = "Option::is_none")]
    format: Option<String>,

    /// Language of the script, voice and captions.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    language: Option<String>,

    /// A voice id such as `nova`. Left out, no voice-over.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    voice: Option<String>,

    /// How many videos, 1 to 4.
    #[arg(long, value_parser = clap::value_parser!(i64).range(1..=4))]
    #[serde(skip_serializing_if = "Option::is_none")]
    count: Option<i64>,

    /// AI B-roll cutaways per video, 0 to 2. Needs `--voice`.
    #[arg(long, value_parser = clap::value_parser!(i64).range(0..=2))]
    #[serde(skip_serializing_if = "Option::is_none")]
    broll: Option<i64>,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Args)]
pub struct RemixArgs {
    #[command(flatten)]
    body: RemixBody,

    #[command(flatten)]
    wait: WaitArgs,

    #[command(flatten)]
    idempotency: IdempotencyArgs,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemixBody {
    /// The viral video: a TikTok, YouTube or Instagram link.
    #[arg(value_name = "URL")]
    url: String,

    /// What your video is about. Left out, the workspace brand.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    topic: Option<String>,

    /// Target length.
    #[arg(long, value_parser = ["15s", "30s", "60s"])]
    #[serde(skip_serializing_if = "Option::is_none")]
    length: Option<String>,

    /// A deck format, or `auto` to follow the source.
    #[arg(long, value_parser = [
        "auto", "walloftext", "slideshow", "greenscreen", "listicle", "ranking", "splitscreen",
        "askmeanything", "statvideo", "fadein",
    ])]
    #[serde(skip_serializing_if = "Option::is_none")]
    format: Option<String>,

    /// Language of the script, voice and captions.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    language: Option<String>,

    /// A voice id such as `nova`. Left out, no voice-over.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    voice: Option<String>,

    /// How many videos, 1 to 4.
    #[arg(long, value_parser = clap::value_parser!(i64).range(1..=4))]
    #[serde(skip_serializing_if = "Option::is_none")]
    count: Option<i64>,

    /// AI B-roll cutaways per video, 0 to 2. Needs `--voice`.
    #[arg(long, value_parser = clap::value_parser!(i64).range(0..=2))]
    #[serde(skip_serializing_if = "Option::is_none")]
    broll: Option<i64>,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Args)]
pub struct EditArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    body: EditBody,

    #[command(flatten)]
    wait: WaitArgs,

    #[command(flatten)]
    idempotency: IdempotencyArgs,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditBody {
    /// One scene, hook first. Repeat for each scene, up to 12.
    #[arg(long, visible_alias = "scene", value_name = "TEXT", required = true)]
    #[serde(serialize_with = "scene_objects")]
    scenes: Vec<String>,

    /// Which output of the video to edit.
    #[arg(long, value_parser = clap::value_parser!(i64).range(0..=3))]
    #[serde(skip_serializing_if = "Option::is_none")]
    output_index: Option<i64>,

    /// A voice id. `none` drops the voice-over. Left out, the original voice.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    voice: Option<String>,

    /// Add a music track. Default true.
    #[arg(long, value_parser = boolish!())]
    #[serde(skip_serializing_if = "Option::is_none")]
    music: Option<bool>,

    /// AI B-roll cutaways, 0 to 2. Left out, as many as the original. Cutaways whose sentence is
    /// still said are reused for free; new ones use the plan.
    #[arg(long, value_parser = clap::value_parser!(i64).range(0..=2))]
    #[serde(skip_serializing_if = "Option::is_none")]
    broll: Option<i64>,
}

/// `--scene` texts as the `{ text }` objects the API takes.
fn scene_objects<S: serde::Serializer>(
    scenes: &[String],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    use serde::ser::SerializeSeq as _;
    let mut seq = serializer.serialize_seq(Some(scenes.len()))?;
    for text in scenes {
        seq.serialize_element(&serde_json::json!({ "text": text }))?;
    }
    seq.end()
}

#[derive(Debug, Clone, Args)]
pub struct ClipArgs {
    #[command(flatten)]
    body: ClipBody,

    #[command(flatten)]
    wait: WaitArgs,

    #[command(flatten)]
    idempotency: IdempotencyArgs,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipBody {
    /// A public URL of the video file.
    #[arg(value_name = "URL", required_unless_present = "asset_id")]
    #[serde(skip_serializing_if = "Option::is_none")]
    media_url: Option<String>,

    /// A video in the asset library, instead of a URL.
    #[arg(long, conflicts_with = "media_url")]
    #[serde(skip_serializing_if = "Option::is_none")]
    asset_id: Option<String>,

    /// How many clips, 1 to 10.
    #[arg(long, value_parser = clap::value_parser!(i64).range(1..=10))]
    #[serde(skip_serializing_if = "Option::is_none")]
    count: Option<i64>,

    /// The longest a clip may run.
    #[arg(long, value_parser = ["15s", "30s", "60s"])]
    #[serde(skip_serializing_if = "Option::is_none")]
    length: Option<String>,

    /// Language of the speech.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    language: Option<String>,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Args)]
pub struct BulkArgs {
    #[command(flatten)]
    body: BulkBody,

    #[command(flatten)]
    wait: WaitArgs,

    #[command(flatten)]
    idempotency: IdempotencyArgs,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BulkBody {
    /// The file: `@prompts.csv` to read a file, `@-` to read a pipe, or the text inline.
    #[arg(long)]
    csv: Option<TextSource>,

    /// Rows as a JSON array instead of a file, or `@rows.json`.
    #[arg(long)]
    rows: Option<JsonSource>,

    /// The zone a `schedule_at` without an offset is read in.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    timezone: Option<String>,

    /// Check the rows and create nothing.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    validate_only: Option<bool>,

    /// AI B-roll cutaways, 0 to 2, for each row with a voice and no `broll` column value.
    #[arg(long, value_parser = clap::value_parser!(i64).range(0..=2))]
    #[serde(skip_serializing_if = "Option::is_none")]
    broll: Option<i64>,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Subcommand)]
pub enum GenerationsCmd {
    /// Generate suggestions. The same command as `looptake generate`.
    Create(GenerateArgs),

    /// List suggestions.
    List(GenerationsListArgs),

    /// Read one suggestion in full, including its deck.
    Get(PathOnlyArgs),

    /// Accept a suggestion into a renderable piece of content.
    Accept(PathWaitArgs),

    /// Create A/B hook variants of a suggestion.
    Variants(GenerationsVariantsArgs),
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerationsListArgs {
    /// Only suggestions in this state.
    #[arg(long, value_parser = generation_status_values())]
    status: Option<String>,

    #[command(flatten)]
    #[serde(flatten)]
    page: Pagination,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Args)]
pub struct GenerationsVariantsArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    body: GenerationsVariantsBody,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerationsVariantsBody {
    /// How many hook variants to produce, 2 to 5.
    #[arg(long, value_parser = clap::value_parser!(i64).range(2..=5))]
    count: Option<i64>,
}

// ── posts ──

/// The one command whose arguments are much larger than its siblings'.
///
/// `posts create` accepts every content source, so its struct is wide. clap's derive needs the
/// variant's field to implement `Args`, so it cannot be boxed here.
#[allow(
    clippy::large_enum_variant,
    reason = "parsed once per invocation; clap cannot box it"
)]
#[derive(Debug, Clone, Subcommand)]
pub enum PostsCmd {
    /// Create a post from a suggestion, a piece of content, a deck or a video.
    Create(Box<PostsCreateArgs>),

    /// List posts.
    List(PostsListArgs),

    /// Read one post with its per-account results.
    Get(PathWaitArgs),

    /// Cancel a post that has not published yet: draft, queued or scheduled.
    Cancel(PathOnlyArgs),

    /// Approve a post waiting for review. A person has to make this call, not a key.
    ///
    /// The API takes the decider from the signed-in member, so under any key this exits 3
    /// (forbidden). Listed so every published endpoint is reachable.
    Approve(PostsDecisionArgs),

    /// Reject a pending post, or re-open a rejected one. A person has to make this call too.
    Reject(PostsDecisionArgs),

    /// Show what each selected account would actually receive, without creating anything.
    ///
    /// Takes the same flags as `posts create` and answers the publish request per target. Writes
    /// and charges nothing; refusals come back against each account, not as errors.
    Preview(PostsPreviewArgs),

    /// Import a whole CSV of posts, all of it or none of it.
    ///
    /// Every row needs `caption` and `videoUrl`; `scheduledTime` and `hashtags` are optional;
    /// unknown columns are refused. Without `--schedule scheduled` every row lands as a held
    /// draft. Run `--validate-only` first: it shows the resolved UTC instant of every row.
    Import(PostsImportArgs),

    /// Move a post that has not published yet to a different time.
    ///
    /// Needs `posts:write`. Moving an `approved` post puts it back to `pending` until someone
    /// approves again.
    Reschedule(PostsRescheduleArgs),

    /// Release a draft, so it goes out at the time it already carries.
    ///
    /// The only way a `--schedule draft` post publishes. With a `scheduledTime` it becomes
    /// `scheduled`, without one `queued`. It does not bypass review: in a workspace that requires
    /// approval it lands `pending`.
    Publish(PathOnlyArgs),

    /// Fix the caption or the hashtags of a post that has not gone out.
    ///
    /// The post keeps its id, approval and short links. Takes `--declarations` too. A change to
    /// an `approved` post puts it back to `pending`; re-sending identical values does not.
    Edit(PostsEditArgs),
}

/// `looptake posts reschedule <id> --scheduled-time 2026-09-04T09:00:00Z`
#[derive(Debug, Clone, Args)]
pub struct PostsRescheduleArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    body: PostsRescheduleBody,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PostsRescheduleBody {
    /// The new instant, ISO 8601. Must be in the future.
    #[arg(long, required = true)]
    scheduled_time: Option<String>,

    /// The IANA zone the new time was chosen in. Omitted keeps the zone the post already carries.
    #[arg(long)]
    timezone: Option<String>,
}

/// `looptake posts edit <id> --caption "…"`
#[derive(Debug, Clone, Args)]
pub struct PostsEditArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    body: PostsEditBody,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PostsEditBody {
    /// The new caption. Omitted leaves it alone; `--caption ""` clears it.
    #[arg(long)]
    caption: Option<String>,

    /// The new hashtags, replacing the whole list. Omitted leaves them alone.
    ///
    /// Comma-separated; they count towards the caption limit.
    #[arg(long, value_delimiter = ',')]
    hashtags: Option<Vec<String>>,

    /// The words every account gets, as JSON under `vicevox`, replacing the **whole object**.
    ///
    /// A field left out goes back to the post's own; `--per-platform '{}'` clears it. Omitting the
    /// flag leaves the words alone.
    #[arg(long)]
    per_platform: Option<JsonSource>,

    /// Replace the declarations object as a whole, as JSON. Any field you omit inside it is written
    /// back as null, which is how a disclosure is retracted.
    #[arg(long)]
    declarations: Option<JsonSource>,
}

/// `looptake posts approve <id> --reason "…"`
///
/// One type for both decisions: the API takes the same body for both.
#[derive(Debug, Clone, Args)]
pub struct PostsDecisionArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    body: PostsDecisionBody,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PostsDecisionBody {
    /// Why. Kept on the decision and shown to whoever scheduled the post. Up to 500 characters.
    #[arg(long)]
    reason: Option<String>,
}

/// `looptake posts preview --vicevox acc_1 --caption "…"`
///
/// No `--idempotency-key`: the request writes nothing.
#[derive(Debug, Clone, Args)]
pub struct PostsPreviewArgs {
    #[command(flatten)]
    body: PostsPreviewBody,

    #[command(flatten)]
    accounts: PlatformAccounts,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PostsPreviewBody {
    /// The accounts to preview against, as JSON. Example: `{"vicevox": ["acc_1"]}`
    ///
    /// Optional to the parser so `--vicevox` can supply it; required in `prepare`.
    #[arg(long)]
    selected_accounts: Option<JsonSource>,

    /// A piece that has already rendered. Without it the video's length and shape checks do not
    /// run.
    #[arg(long)]
    content_id: Option<String>,

    /// The caption, previewed exactly as it would be stored.
    #[arg(long)]
    caption: Option<String>,

    /// Hashtags, without the #. Joined onto the caption in the previewed body text.
    #[arg(long, value_delimiter = ',')]
    hashtags: Option<Vec<String>>,

    /// The words every account gets instead of `--caption`/`--hashtags`, as JSON under `vicevox`.
    ///
    /// Each target comes back with its own body text and title.
    #[arg(long)]
    per_platform: Option<JsonSource>,

    /// TikTok publishing options, as JSON. What comes back is what the publisher would send.
    #[arg(long)]
    tiktok_options: Option<JsonSource>,

    /// Declarations, as JSON. Each target lists all five.
    #[arg(long)]
    declarations: Option<JsonSource>,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

impl PostsPreviewArgs {
    /// Resolve the JSON arguments and require the one field the parser cannot.
    ///
    /// No content-source rule: a preview of the text and declarations needs no video.
    fn prepare(&mut self, io: &dyn InputSource) -> Result<(), CliError> {
        if let Some(selected) = self.body.selected_accounts.as_mut() {
            selected.resolve("selected-accounts", io)?;
        }
        resolve_json(&mut self.body.tiktok_options, "tiktok-options", io)?;
        resolve_json(&mut self.body.declarations, "declarations", io)?;
        resolve_json(&mut self.body.per_platform, "per-platform", io)?;
        self.accounts.merge_into(&mut self.body.selected_accounts);

        if !self
            .body
            .selected_accounts
            .as_ref()
            .is_some_and(JsonSource::has_any_entry)
        {
            return Err(CliError::usage("no accounts selected").with_hint(
                "A preview is per account. Pass --vicevox with ids from `looptake accounts list`, or --selected-accounts with the JSON object.",
            ));
        }
        Ok(())
    }
}

/// `looptake posts import --csv @plan.csv --vicevox acc_1 --timezone Europe/Lisbon`
///
/// No `--wait`: the call returns once the whole file is committed, and the per-row media fetch
/// has no single status. Use `posts get <id> --wait` for one row.
#[derive(Debug, Clone, Args)]
pub struct PostsImportArgs {
    #[command(flatten)]
    body: PostsImportBody,

    #[command(flatten)]
    accounts: PlatformAccounts,

    #[command(flatten)]
    idempotency: IdempotencyArgs,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PostsImportBody {
    /// The file: `@plan.csv` to read a file, `@-` to read a pipe, or the text inline.
    #[arg(long, required = true)]
    csv: Option<TextSource>,

    /// The accounts every row publishes to, as JSON. Example: `{"vicevox": ["acc_1"]}`
    ///
    /// Optional to the parser so `--vicevox` can supply it. One set for the whole file.
    #[arg(long)]
    selected_accounts: Option<JsonSource>,

    /// `draft` (the default) holds every row; `scheduled` sends each at its own time.
    ///
    /// No `asap`: networks penalise a hundred posts at once. Under `scheduled` every row needs
    /// a `scheduledTime`.
    #[arg(long, value_parser = one_of(IMPORT_SCHEDULE_MODES))]
    schedule: Option<String>,

    /// The IANA zone the file's times are read in, and the zone the posts are stored in.
    ///
    /// Required whenever the file has a `scheduledTime` column; there is no default.
    #[arg(long)]
    timezone: Option<String>,

    /// Declarations for every post in the file, as JSON.
    #[arg(long)]
    declarations: Option<JsonSource>,

    /// Read the file, report what it would create, and write nothing.
    ///
    /// Unlike the global `--dry-run`, this sends the request, so the API reports how it read the
    /// file's times.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    validate_only: Option<bool>,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

impl PostsImportArgs {
    /// Resolve the file and the JSON arguments, and require the one field the parser cannot.
    fn prepare(&mut self, io: &dyn InputSource) -> Result<(), CliError> {
        if let Some(csv) = self.body.csv.as_mut() {
            csv.resolve("csv", io)?;
        }
        if let Some(selected) = self.body.selected_accounts.as_mut() {
            selected.resolve("selected-accounts", io)?;
        }
        resolve_json(&mut self.body.declarations, "declarations", io)?;
        self.accounts.merge_into(&mut self.body.selected_accounts);

        if !self
            .body
            .selected_accounts
            .as_ref()
            .is_some_and(JsonSource::has_any_entry)
        {
            return Err(CliError::usage("no accounts selected").with_hint(
                "Every row in the file publishes to the same accounts. Pass --vicevox with ids from `looptake accounts list`, or --selected-accounts with the JSON object.",
            ));
        }
        // An empty file is a certain refusal (the API refuses it too); skip the round trip.
        if self
            .body
            .csv
            .as_ref()
            .and_then(TextSource::text)
            .is_some_and(|text| text.trim().is_empty())
        {
            return Err(CliError::usage("--csv is empty").with_hint(
                "An import file starts with a header row naming its columns: caption, videoUrl, scheduledTime, hashtags.",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Args)]
pub struct PostsCreateArgs {
    #[command(flatten)]
    body: PostsCreateBody,

    #[command(flatten)]
    accounts: PlatformAccounts,

    #[command(flatten)]
    wait: WaitArgs,

    #[command(flatten)]
    idempotency: IdempotencyArgs,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PostsCreateBody {
    /// Publish an accepted suggestion.
    #[arg(long, visible_alias = "suggestion")]
    suggestion_id: Option<String>,

    /// Publish a piece of content that is already rendered.
    #[arg(long, visible_alias = "content")]
    content_id: Option<String>,

    /// A deck to render, as JSON, @file.json or @- for stdin. Needs --format.
    #[arg(long)]
    deck: Option<JsonSource>,

    /// How to read the deck.
    #[arg(long, value_parser = format_values())]
    format: Option<String>,

    /// Publish a video that already exists.
    #[arg(long)]
    video_url: Option<String>,

    /// Publish a still or a carousel.
    #[arg(long, value_delimiter = ',')]
    images: Option<Vec<String>>,

    /// A cover image, stored and shown in the app. No network receives it.
    #[arg(long)]
    thumbnail_url: Option<String>,

    /// The accounts to publish to, as JSON. Example: `{"vicevox": ["acc_1"]}`
    #[arg(long)]
    selected_accounts: Option<JsonSource>,

    /// Publish as soon as it is ready, at --scheduled-time, or save it as a draft.
    ///
    /// A `draft` queues nothing until `looptake posts publish <id>`; with `--scheduled-time` it
    /// then goes out at that instant.
    #[arg(long, value_parser = one_of(SCHEDULE_MODES))]
    schedule: Option<String>,

    /// When to publish. ISO 8601, in the future.
    #[arg(long, visible_alias = "at")]
    scheduled_time: Option<String>,

    /// The IANA zone --scheduled-time is read in.
    #[arg(long)]
    timezone: Option<String>,

    /// The caption. Overrides the suggestion's.
    #[arg(long)]
    caption: Option<String>,

    /// Hashtags, without the #.
    #[arg(long, value_delimiter = ',')]
    hashtags: Option<Vec<String>>,

    /// The words every account gets instead of `--caption`/`--hashtags`, as JSON under `vicevox`.
    ///
    /// Example: `{"vicevox":{"caption":"Shorter","title":"A headline","visibility":"private"}}`.
    /// Each value must suit each account's network.
    #[arg(long)]
    per_platform: Option<JsonSource>,

    /// Post as the brand or as an influencer.
    #[arg(long, value_parser = one_of(OWNER_TYPES))]
    owner_type: Option<String>,

    /// The influencer to post as.
    #[arg(long, visible_alias = "influencer")]
    influencer_id: Option<String>,

    /// TikTok publishing options for this post, as JSON.
    #[arg(long)]
    tiktok_options: Option<JsonSource>,

    /// Declarations for this post, as JSON: `madeForKids`, `brandedContent`, `brandOrganic`,
    /// `aiGenerated`, `containsSyntheticMedia`. None is required.
    #[arg(long)]
    declarations: Option<JsonSource>,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PostsListArgs {
    /// Only posts in this state.
    #[arg(long, value_parser = post_status_values())]
    status: Option<String>,

    /// The review queue: what is waiting, what was refused, or what nobody was asked about.
    ///
    /// Combines with `--status`: a post can be `scheduled` and `pending` at once.
    #[arg(long, value_parser = approval_filter_values())]
    approval: Option<String>,

    /// Only posts produced by one automation.
    #[arg(long, visible_alias = "automation")]
    automation_id: Option<String>,

    /// Only posts published as one presenter.
    ///
    /// After a consent withdrawal, this lists the live posts. Deleting the presenter clears the
    /// link, so take the list first.
    #[arg(long, visible_alias = "influencer")]
    influencer_id: Option<String>,

    /// Earliest scheduled time, ISO 8601.
    #[arg(long)]
    from: Option<String>,

    /// Latest scheduled time, ISO 8601.
    #[arg(long)]
    to: Option<String>,

    #[command(flatten)]
    #[serde(flatten)]
    page: Pagination,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

/// `looptake calendar --from 2026-09-01 --to 2026-09-30`
#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarArgs {
    /// Start of the range, ISO 8601 date.
    #[arg(long)]
    from: String,

    /// End of the range, ISO 8601 date.
    #[arg(long)]
    to: String,

    /// Only posts in this state.
    #[arg(long, value_parser = post_status_values())]
    status: Option<String>,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

// ── automations ──

#[derive(Debug, Clone, Subcommand)]
pub enum AutomationsCmd {
    /// Create an automation in draft.
    Create(AutomationsCreateArgs),

    /// List automations.
    List(AutomationsListArgs),

    /// Read one automation.
    Get(PathWaitArgs),

    /// Edit a draft automation.
    Update(AutomationsUpdateArgs),

    /// Generate the batch of posts for an automation.
    Generate(PathWaitArgs),

    /// Add days to a launched automation.
    Extend(AutomationsExtendArgs),

    /// Launch an automation: its posts become scheduled.
    Launch(PathIdempotentArgs),

    /// Hold a launched automation. Nothing is cancelled and nothing loses its slot.
    Pause(PathOnlyArgs),

    /// Give a held automation back, moving the rest of its calendar forward by the hold.
    Resume(PathOnlyArgs),

    /// Cancel an automation and everything it has not published.
    Cancel(PathOnlyArgs),

    /// List the posts an automation produced.
    Posts(AutomationsPostsArgs),
}

#[derive(Debug, Clone, Args)]
pub struct AutomationsCreateArgs {
    #[command(flatten)]
    body: AutomationsCreateBody,

    #[command(flatten)]
    accounts: PlatformAccounts,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationsCreateBody {
    /// A name you will recognise in the calendar.
    #[arg(long)]
    name: String,

    /// The cadence, as JSON, with `postsPerDay`, `days`, `startDate`, `times` and `timezone`.
    #[arg(long)]
    cadence: Option<JsonSource>,

    /// The accounts to publish to, as JSON: `{"vicevox": ["acc_1"]}`.
    #[arg(long)]
    selected_accounts: Option<JsonSource>,

    /// Generation settings for the batch, as JSON.
    #[arg(long)]
    settings: Option<JsonSource>,

    /// Post as the brand or as an influencer.
    #[arg(long, value_parser = one_of(OWNER_TYPES))]
    owner_type: Option<String>,

    /// The influencer to post as.
    #[arg(long, visible_alias = "influencer")]
    influencer_id: Option<String>,

    /// TikTok publishing options, as JSON.
    #[arg(long)]
    tiktok_options: Option<JsonSource>,

    /// Declarations every post this run schedules is created with, as JSON: `madeForKids`,
    /// `brandedContent`, `brandOrganic`, `aiGenerated`, `containsSyntheticMedia`.
    #[arg(long)]
    declarations: Option<JsonSource>,

    // The API resolves the workspace from the body, so a multi-brand team needs this to create
    // an automation outside the default workspace.
    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationsListArgs {
    #[command(flatten)]
    #[serde(flatten)]
    page: Pagination,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Args)]
pub struct AutomationsUpdateArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    body: AutomationsUpdateBody,

    // `PATCH /automations/{id}` takes `selectedAccounts` like `POST /automations`, so it gets the
    // same shorthand flags.
    #[command(flatten)]
    accounts: PlatformAccounts,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationsUpdateBody {
    /// Rename the automation.
    #[arg(long)]
    name: Option<String>,

    /// Replace the cadence, as JSON.
    #[arg(long)]
    cadence: Option<JsonSource>,

    /// Replace the target accounts, as JSON.
    #[arg(long)]
    selected_accounts: Option<JsonSource>,

    /// Replace the generation settings, as JSON.
    #[arg(long)]
    settings: Option<JsonSource>,

    /// TikTok publishing options, as JSON.
    #[arg(long)]
    tiktok_options: Option<JsonSource>,

    /// Replace the declarations object as a whole, as JSON. Any field you omit inside it is written
    /// back as null, which is how a disclosure is retracted.
    #[arg(long)]
    declarations: Option<JsonSource>,

    /// Post as the brand or as an influencer. Omit to keep the owner.
    #[arg(long, value_parser = one_of(OWNER_TYPES))]
    owner_type: Option<String>,

    /// The influencer to post as. Needs --owner-type.
    #[arg(long, visible_alias = "influencer", requires = "owner_type")]
    influencer_id: Option<String>,
}

#[derive(Debug, Clone, Args)]
pub struct AutomationsExtendArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    body: AutomationsExtendBody,

    #[command(flatten)]
    wait: WaitArgs,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationsExtendBody {
    /// How many more days to schedule.
    #[arg(long, value_parser = clap::value_parser!(i64).range(1..))]
    days: i64,
}

#[derive(Debug, Clone, Args)]
pub struct AutomationsPostsArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    query: AutomationsPostsQuery,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationsPostsQuery {
    /// Only posts in this state.
    #[arg(long, value_parser = post_status_values())]
    status: Option<String>,

    #[command(flatten)]
    #[serde(flatten)]
    page: Pagination,
}

// ── influencers ──

#[derive(Debug, Clone, Subcommand)]
pub enum InfluencersCmd {
    /// List AI influencers.
    List(InfluencersListArgs),

    /// Create an AI influencer.
    Create(InfluencersCreateArgs),

    /// Get an upload URL for a release or a recorded statement. Free.
    ///
    /// Upload the file to the returned `uploadUrl`, then name the `artefactId` in the `consent`
    /// block of `influencers create` or in `--artefact` on `influencers consent`.
    ConsentArtefact(InfluencersConsentArtefactArgs),

    /// Attest, withdraw or refuse consent for a likeness that already exists.
    Consent(InfluencersConsentArgs),

    /// Read one influencer.
    Get(PathOnlyArgs),

    /// Delete an influencer and free its plan slot. Refunds nothing.
    ///
    /// Every video rendered from it goes with it, and so does its consent history. Posts already
    /// published are untouched.
    Delete(PathOnlyArgs),

    /// List the videos rendered for an influencer.
    Videos(InfluencersVideosArgs),

    /// Render a talking-head video. Uses the plan per second of video.
    Render(InfluencersRenderArgs),
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InfluencersListArgs {
    /// Match against the name and the description.
    #[arg(long)]
    search: Option<String>,

    /// Only influencers in this niche.
    #[arg(long)]
    niche: Option<String>,

    #[command(flatten)]
    #[serde(flatten)]
    page: Pagination,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Args)]
pub struct InfluencersCreateArgs {
    #[command(flatten)]
    body: InfluencersCreateBody,

    #[command(flatten)]
    idempotency: IdempotencyArgs,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InfluencersCreateBody {
    /// The name the influencer posts under.
    #[arg(long)]
    name: String,

    /// A portrait to build the character from.
    #[arg(long)]
    image_url: String,

    /// What the portrait is: an invented character, or a likeness of a living human being.
    ///
    /// Optional, as the API publishes it, but an absent `subject` means `real_person`, which
    /// needs `--consent`. [`Self::prepare`] applies that default and refuses locally.
    #[arg(long, value_parser = subject_kind_values())]
    subject: Option<String>,

    /// The release, as JSON, @file.json or @- for stdin. Required with --subject `real_person`.
    ///
    /// `{ statement, subjectName?, artefact: { id, filename, kind } }`, where the artefact is
    /// what `influencers consent-artefact` returned after the upload finished. Refused with a
    /// synthetic subject, which has nobody to hold a release from.
    #[arg(long)]
    consent: Option<JsonSource>,

    /// Who they are, in a sentence.
    #[arg(long)]
    description: Option<String>,

    /// The niche they speak to.
    #[arg(long)]
    niche: Option<String>,

    /// Presented gender.
    #[arg(long)]
    gender: Option<String>,

    /// Apparent age.
    #[arg(long, value_parser = clap::value_parser!(i64).range(0..))]
    age: Option<i64>,

    /// Apparent ethnicity.
    #[arg(long)]
    ethnicity: Option<String>,

    /// Free-form tags.
    #[arg(long, value_delimiter = ',')]
    tags: Option<Vec<String>>,

    // The API resolves the workspace from the body, so without this a multi-brand team could
    // only create influencers in the default workspace.
    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

/// `looptake influencers consent-artefact --kind written_release --filename release.pdf --bytes N`
#[derive(Debug, Clone, Args)]
pub struct InfluencersConsentArtefactArgs {
    #[command(flatten)]
    body: InfluencersConsentArtefactBody,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InfluencersConsentArtefactBody {
    /// What the document is. Decides which extensions --filename may carry.
    #[arg(long, value_parser = artefact_kind_values())]
    kind: String,

    /// A plain name with its extension: letters, digits, `.`, `_` and `-` only.
    #[arg(long)]
    filename: String,

    /// The exact size of the file, in bytes.
    ///
    /// Signed into the upload URL, so any other length is refused. Range-checked here so the
    /// URL is not spent on a rejected upload.
    #[arg(long, value_parser = clap::value_parser!(i64).range(1..=33_554_432))]
    bytes: i64,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

/// `looptake influencers consent <id> --action withdraw --statement "…"`
#[derive(Debug, Clone, Args)]
pub struct InfluencersConsentArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    body: InfluencersConsentBody,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InfluencersConsentBody {
    /// What is being recorded.
    #[arg(long, value_parser = consent_action_values())]
    action: String,

    /// What was agreed, withdrawn or refused, in your own words. Up to 2,000 characters.
    #[arg(long)]
    statement: String,

    /// Who the subject is. Up to 120 characters.
    #[arg(long)]
    subject_name: Option<String>,

    /// The lodged document, as JSON, @file.json or @- for stdin. Required with --action attest.
    ///
    /// `{ id, filename, kind }` from `influencers consent-artefact`. Optional on withdraw and
    /// refuse, so stopping is never harder than consenting; stored when given.
    #[arg(long)]
    artefact: Option<JsonSource>,
}

#[derive(Debug, Clone, Args)]
pub struct InfluencersVideosArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    query: Pagination,
}

#[derive(Debug, Clone, Args)]
pub struct InfluencersRenderArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    body: InfluencersRenderBody,

    #[command(flatten)]
    wait: WaitArgs,

    #[command(flatten)]
    idempotency: IdempotencyArgs,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InfluencersRenderBody {
    /// What they say.
    #[arg(long)]
    script: String,

    /// Override the influencer's portrait for this video.
    #[arg(long)]
    image_url: Option<String>,

    /// Spoken language, as a BCP 47 tag.
    #[arg(long, value_parser = language_tags())]
    language: Option<String>,

    /// Seconds of video. Drives the price.
    #[arg(long, value_parser = clap::value_parser!(i64).range(1..))]
    duration: Option<i64>,

    /// Rendering mode, when the provider offers more than one.
    #[arg(long)]
    mode: Option<String>,
}

// ── videos ──

#[derive(Debug, Clone, Subcommand)]
pub enum VideosCmd {
    /// Read one rendered influencer video.
    Get(PathWaitArgs),
}

// ── assets ──

#[derive(Debug, Clone, Subcommand)]
pub enum AssetsCmd {
    /// List assets.
    List(AssetsListArgs),

    /// Register a file that already exists at a URL.
    Create(AssetsCreateArgs),

    /// Get a URL to upload a file to. PUT the file there, then run `assets complete`.
    Upload(AssetsUploadArgs),

    /// Add an uploaded file to the library.
    Complete(AssetsCompleteArgs),

    /// Rename an asset, refile it, like it, or change what Turbo may use.
    Update(AssetsUpdateArgs),

    /// Delete an asset and the file behind it.
    Delete(PathOnlyArgs),

    /// An asset's public link, if it has one.
    Link(PathOnlyArgs),

    /// Share an asset by link, or change its link.
    Share(ShareArgs),

    /// Revoke an asset's public link.
    Unshare(PathOnlyArgs),
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetsListArgs {
    /// Only assets of this kind.
    #[arg(long, value_parser = one_of(ASSET_KINDS))]
    kind: Option<String>,

    /// Only assets that came from here.
    #[arg(long, value_parser = one_of(ASSET_SOURCES))]
    source: Option<String>,

    /// Only liked assets, or only the others.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    liked: Option<bool>,

    /// Words to find in the name or the category.
    #[arg(long)]
    search: Option<String>,

    /// Added at or after this time, ISO 8601.
    #[arg(long)]
    from: Option<String>,

    /// Added before this time, ISO 8601.
    #[arg(long)]
    to: Option<String>,

    /// Only assets in this category.
    #[arg(long)]
    category: Option<String>,

    /// Only assets the Turbo formats may use.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    turbo_enabled: Option<bool>,

    #[command(flatten)]
    #[serde(flatten)]
    page: Pagination,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetsCreateArgs {
    /// Where the file is.
    #[arg(long)]
    url: String,

    /// What kind of file it is.
    #[arg(long, value_parser = one_of(ASSET_KINDS))]
    kind: Option<String>,

    /// A name for the library.
    #[arg(long)]
    name: Option<String>,

    /// A category for the library.
    #[arg(long)]
    category: Option<String>,

    /// Let the Turbo formats draw on this file. Off by default.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    turbo_enabled: Option<bool>,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

/// `looptake assets upload --filename aisle.mp4 --content-type video/mp4 --bytes N`
#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetsUploadArgs {
    /// The file's name, shown in the library.
    #[arg(long)]
    filename: String,

    /// The file's type.
    #[arg(long, value_parser = one_of(UPLOAD_TYPES))]
    content_type: String,

    /// The exact size of the file, in bytes. Signed into the upload URL.
    #[arg(long, value_parser = clap::value_parser!(i64).range(1..=524_288_000))]
    bytes: i64,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

/// `looptake assets complete <id> --name "Warehouse aisle"`
#[derive(Debug, Clone, Args)]
pub struct AssetsCompleteArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    body: AssetsCompleteBody,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetsCompleteBody {
    /// A name for the library. Defaults to the stored filename.
    #[arg(long)]
    name: Option<String>,

    /// A category for the library.
    #[arg(long)]
    category: Option<String>,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Args)]
pub struct AssetsUpdateArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    body: AssetsUpdateBody,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetsUpdateBody {
    /// A new name for the library.
    #[arg(long)]
    name: Option<String>,

    /// A new category. Pass an empty string to clear the grouping.
    #[arg(long)]
    category: Option<String>,

    /// Whether the Turbo formats may draw on this file.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    turbo_enabled: Option<bool>,

    /// Like the asset, or take the mark back.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    liked: Option<bool>,
}

// ── content ──

#[derive(Debug, Clone, Subcommand)]
pub enum ContentCmd {
    /// Read the render status of a piece of content.
    Status(PathWaitArgs),

    /// Download the rendered media. A 409 means this call started the render.
    Download(PathWaitArgs),

    /// Swap the person in a video for a character.
    CharacterSwap(StudioArgs<CharacterSwapBody>),

    /// A presenter beside an app screen recording.
    GreenScreenMobile(StudioArgs<GreenScreenMobileBody>),

    /// Recreate a video that is already working, shot for shot.
    CloneVideo(StudioArgs<CloneVideoBody>),

    /// An avatar reading a script.
    TalkingHead(StudioArgs<TalkingHeadBody>),

    /// An avatar keyed over a demo video.
    TalkingHeadGreenScreen(StudioArgs<TalkingHeadGreenScreenBody>),

    /// A two-shot question and answer.
    Interview(StudioArgs<InterviewBody>),

    /// A presenter holding the product.
    ProductSpokesperson(StudioArgs<ProductSpokespersonBody>),

    /// Four panes at once.
    GridVideo(StudioArgs<GridVideoBody>),

    /// A numbered list, one beat per item.
    Listicle(StudioArgs<ListicleBody>),

    /// A question answered on screen.
    AskMeAnything(StudioArgs<PromptOnlyBody>),

    /// A countdown.
    Ranking(StudioArgs<PromptOnlyBody>),

    /// Two panes, side by side.
    SplitScreen(StudioArgs<SplitScreenBody>),

    /// A single image resolving out of the dark.
    FadeInVideo(StudioArgs<FadeInVideoBody>),

    /// A borrowed hook cut into your own demo.
    HookDemo(StudioArgs<HookDemoBody>),
}

/// Every studio render takes a body, the wait flags and an idempotency override.
///
/// A studio render uses the plan's budget, so the idempotency key makes a retry after a dropped
/// connection free.
#[derive(Debug, Clone, Args)]
pub struct StudioArgs<T: Args + Serialize + Clone + std::fmt::Debug> {
    #[command(flatten)]
    body: T,

    #[command(flatten)]
    wait: WaitArgs,

    #[command(flatten)]
    idempotency: IdempotencyArgs,
}

/// `influencerId`, `name` and `workspaceId`, on every studio render.
#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StudioCommon {
    /// Attribute the render to an influencer.
    #[arg(long, visible_alias = "influencer")]
    influencer_id: Option<String>,

    /// A name for the piece in the library.
    #[arg(long)]
    name: Option<String>,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

/// The prompt pair the seven generated formats share.
#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptCommon {
    /// What the piece is about. Defaults to the brand context.
    #[arg(long)]
    prompt: Option<String>,

    /// Name the business on screen.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    mention_business: Option<bool>,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterSwapBody {
    /// The source video.
    #[arg(long)]
    video_url: String,

    /// The face to put in it.
    #[arg(long, visible_alias = "character")]
    character_image_url: String,

    /// A scene description for the swap.
    #[arg(long)]
    scene: Option<String>,

    /// Keep the source video's audio instead of re-voicing it.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    keep_source_audio: Option<bool>,

    #[command(flatten)]
    #[serde(flatten)]
    common: StudioCommon,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GreenScreenMobileBody {
    /// A screenshot or screen recording of the app.
    #[arg(long, visible_alias = "screenshot")]
    app_screenshot: String,

    /// The presenter to key in front of it.
    #[arg(long, visible_alias = "presenter")]
    presenter_image: String,

    /// What the presenter says.
    #[arg(long)]
    script: String,

    /// Seconds of video.
    #[arg(long, value_parser = clap::value_parser!(i64).range(1..))]
    duration: Option<i64>,

    /// Spoken language, as a BCP 47 tag.
    #[arg(long, value_parser = language_tags())]
    language: Option<String>,

    /// Burn captions into the video.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    caption_overlay: Option<bool>,

    #[command(flatten)]
    #[serde(flatten)]
    common: StudioCommon,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CloneVideoBody {
    /// The character to place in the recreation.
    #[arg(long)]
    image_url: String,

    /// The video to recreate.
    #[arg(long)]
    video_url: String,

    /// Seconds of video to produce.
    #[arg(long, value_parser = clap::value_parser!(i64).range(1..))]
    video_duration: Option<i64>,

    #[command(flatten)]
    #[serde(flatten)]
    common: StudioCommon,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TalkingHeadBody {
    /// What the avatar says.
    #[arg(long)]
    script: String,

    /// A portrait to speak from.
    #[arg(long, visible_alias = "avatar")]
    avatar_image_url: Option<String>,

    /// Seconds of video.
    #[arg(long, value_parser = clap::value_parser!(i64).range(1..))]
    duration: Option<i64>,

    /// Spoken language, as a BCP 47 tag.
    #[arg(long, value_parser = language_tags())]
    language: Option<String>,

    /// Rendering mode, when the provider offers more than one.
    #[arg(long)]
    mode: Option<String>,

    /// Presented gender, when generating the avatar.
    #[arg(long)]
    gender: Option<String>,

    /// Apparent age, when generating the avatar.
    #[arg(long, value_parser = clap::value_parser!(i64).range(0..))]
    age: Option<i64>,

    /// Apparent ethnicity, when generating the avatar.
    #[arg(long)]
    ethnicity: Option<String>,

    /// How the avatar should look, in words.
    #[arg(long)]
    appearance: Option<String>,

    /// Extra portraits for consistency.
    #[arg(long, value_delimiter = ',')]
    reference_images: Option<Vec<String>>,

    /// Burn captions into the video.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    caption_overlay: Option<bool>,

    #[command(flatten)]
    #[serde(flatten)]
    common: StudioCommon,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TalkingHeadGreenScreenBody {
    /// What the avatar says.
    #[arg(long)]
    script: String,

    /// The portrait to speak from.
    #[arg(long, visible_alias = "avatar")]
    avatar_image_url: String,

    /// The demo the avatar stands in front of.
    #[arg(long, visible_alias = "demo")]
    demo_video_url: String,

    /// A poster frame for the demo.
    #[arg(long)]
    demo_thumb: Option<String>,

    /// Where the avatar stands.
    #[arg(long)]
    avatar_position: Option<String>,

    /// Seconds of video.
    #[arg(long, value_parser = clap::value_parser!(i64).range(1..))]
    duration: Option<i64>,

    /// Spoken language, as a BCP 47 tag.
    #[arg(long, value_parser = language_tags())]
    language: Option<String>,

    /// Burn captions into the video.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    caption_overlay: Option<bool>,

    #[command(flatten)]
    #[serde(flatten)]
    common: StudioCommon,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InterviewBody {
    /// The question and the answer.
    #[arg(long)]
    script: String,

    /// A portrait to speak from.
    #[arg(long, visible_alias = "avatar")]
    avatar_image_url: Option<String>,

    /// Seconds of video.
    #[arg(long, value_parser = clap::value_parser!(i64).range(1..))]
    duration: Option<i64>,

    /// Spoken language, as a BCP 47 tag.
    #[arg(long, value_parser = language_tags())]
    language: Option<String>,

    /// Presented gender, when generating the avatar.
    #[arg(long)]
    gender: Option<String>,

    /// Apparent age, when generating the avatar.
    #[arg(long, value_parser = clap::value_parser!(i64).range(0..))]
    age: Option<i64>,

    /// Apparent ethnicity, when generating the avatar.
    #[arg(long)]
    ethnicity: Option<String>,

    /// How the avatar should look, in words.
    #[arg(long)]
    appearance: Option<String>,

    /// Burn captions into the video.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    caption_overlay: Option<bool>,

    #[command(flatten)]
    #[serde(flatten)]
    common: StudioCommon,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductSpokespersonBody {
    /// What the spokesperson says.
    #[arg(long)]
    script: String,

    /// The spokesperson.
    #[arg(long, visible_alias = "spokesperson")]
    spokesperson_image: Option<String>,

    /// An avatar to generate the spokesperson from instead.
    #[arg(long)]
    avatar_image: Option<String>,

    /// The product they hold.
    #[arg(long, visible_alias = "product")]
    product_image: Option<String>,

    /// A staging instruction for the shot.
    #[arg(long)]
    instruction: Option<String>,

    /// Seconds of video.
    #[arg(long, value_parser = clap::value_parser!(i64).range(1..))]
    duration: Option<i64>,

    /// Spoken language, as a BCP 47 tag.
    #[arg(long, value_parser = language_tags())]
    language: Option<String>,

    /// Burn captions into the video.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    caption_overlay: Option<bool>,

    #[command(flatten)]
    #[serde(flatten)]
    common: StudioCommon,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GridVideoBody {
    #[command(flatten)]
    #[serde(flatten)]
    prompt: PromptCommon,

    /// Compose the grid for a vertical frame.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    portrait: Option<bool>,

    #[command(flatten)]
    #[serde(flatten)]
    common: StudioCommon,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListicleBody {
    #[command(flatten)]
    #[serde(flatten)]
    prompt: PromptCommon,

    /// How the list is laid out.
    #[arg(long)]
    layout: Option<String>,

    #[command(flatten)]
    #[serde(flatten)]
    common: StudioCommon,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptOnlyBody {
    #[command(flatten)]
    #[serde(flatten)]
    prompt: PromptCommon,

    #[command(flatten)]
    #[serde(flatten)]
    common: StudioCommon,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SplitScreenBody {
    #[command(flatten)]
    #[serde(flatten)]
    prompt: PromptCommon,

    /// The on-screen caption.
    #[arg(long)]
    caption: Option<String>,

    #[command(flatten)]
    #[serde(flatten)]
    common: StudioCommon,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FadeInVideoBody {
    #[command(flatten)]
    #[serde(flatten)]
    prompt: PromptCommon,

    /// The image that resolves out of the dark.
    #[arg(long)]
    image_url: Option<String>,

    #[command(flatten)]
    #[serde(flatten)]
    common: StudioCommon,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HookDemoBody {
    /// The hook to open with.
    #[arg(long, visible_alias = "hook")]
    hook_video_url: String,

    /// The demo it cuts to.
    #[arg(long, visible_alias = "demo")]
    demo_video_url: String,

    /// The on-screen caption.
    #[arg(long)]
    caption: Option<String>,

    /// A poster frame for the hook.
    #[arg(long)]
    hook_thumb: Option<String>,

    #[command(flatten)]
    #[serde(flatten)]
    prompt: PromptCommon,

    #[command(flatten)]
    #[serde(flatten)]
    common: StudioCommon,
}

// ── trends, analytics, webhooks, brand ──

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrendsArgs {
    /// Only trends on this network.
    #[arg(long, value_parser = crate::values::trend_platform_values())]
    platform: Option<String>,

    /// Only trends of this kind.
    #[arg(long, value_parser = trend_kind_values())]
    kind: Option<String>,

    #[command(flatten)]
    #[serde(flatten)]
    page: Pagination,
}

#[derive(Debug, Clone, Subcommand)]
pub enum AnalyticsCmd {
    /// Views, likes, followers and CTR over a window.
    Overview(AnalyticsOverviewArgs),

    /// Per-post performance, sortable.
    Posts(AnalyticsPostsArgs),

    /// Write per-post performance to stdout as CSV.
    Export(AnalyticsExportArgs),

    /// Mint a link that shows one period of numbers to somebody with no account.
    Share(AnalyticsShareArgs),

    /// Kill a shared report link.
    Revoke(PathOnlyArgs),
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalyticsOverviewArgs {
    /// The window to summarise. Not with --from/--to.
    #[arg(long, value_parser = one_of(ANALYTICS_WINDOWS))]
    window: Option<String>,

    /// First day of an arbitrary range, YYYY-MM-DD. With --to, and without --window.
    #[arg(long)]
    from: Option<String>,

    /// Last day of an arbitrary range, YYYY-MM-DD. Not after today; at most 366 days from --from.
    #[arg(long)]
    to: Option<String>,

    /// Only accounts on this network, such as `tiktok`.
    #[arg(long, value_parser = network_values())]
    platform: Option<String>,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalyticsPostsArgs {
    /// What to sort on.
    #[arg(long, value_parser = one_of(ANALYTICS_SORTS))]
    sort: Option<String>,

    /// Which way to sort.
    #[arg(long, value_parser = one_of(SORT_ORDERS))]
    order: Option<String>,

    /// Earliest publication date, YYYY-MM-DD.
    #[arg(long)]
    from: Option<String>,

    /// Latest publication date, YYYY-MM-DD.
    #[arg(long)]
    to: Option<String>,

    /// Only accounts on this network, such as `tiktok`.
    #[arg(long, value_parser = network_values())]
    platform: Option<String>,

    #[command(flatten)]
    #[serde(flatten)]
    page: Pagination,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

/// The export takes the per-post filters and no page: a file has no pages.
#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalyticsExportArgs {
    /// What to sort on.
    #[arg(long, value_parser = one_of(ANALYTICS_SORTS))]
    sort: Option<String>,

    /// Which way to sort.
    #[arg(long, value_parser = one_of(SORT_ORDERS))]
    order: Option<String>,

    /// Earliest publication date, YYYY-MM-DD.
    #[arg(long)]
    from: Option<String>,

    /// Latest publication date, YYYY-MM-DD.
    #[arg(long)]
    to: Option<String>,

    /// Only accounts on this network, such as `tiktok`.
    #[arg(long, value_parser = network_values())]
    platform: Option<String>,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalyticsShareArgs {
    /// Who the link is for. Recorded at mint time and the only record of who received the numbers.
    #[arg(long)]
    recipient_label: String,

    /// How far back the frozen period reaches. Not with --from/--to.
    #[arg(long, value_parser = one_of(ANALYTICS_WINDOWS))]
    window: Option<String>,

    /// First day of an arbitrary frozen period, YYYY-MM-DD. With --to, and without --window.
    #[arg(long)]
    from: Option<String>,

    /// Last day of an arbitrary frozen period, YYYY-MM-DD. Not after today.
    #[arg(long)]
    to: Option<String>,

    /// How long the link lives, in days. There is no "never".
    #[arg(long)]
    expires_in_days: Option<i64>,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

// ── the Lab ──

#[derive(Debug, Clone, Subcommand)]
pub enum ModelsCmd {
    /// Every image, video and audio model, with its provider price.
    List(ModelsListArgs),

    /// The provider price of one job on one model.
    Quote(ModelsQuoteArgs),
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelsListArgs {
    /// Only models of this kind. `speech` is text to speech; `transcription` is speech to text.
    #[arg(long, value_parser = one_of(MODEL_KINDS))]
    kind: Option<String>,

    /// Only models with this tag, such as `realism`, `cloning` or `lipsync`.
    #[arg(long)]
    tag: Option<String>,

    /// Only the models a provider this instance has set up serves now.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    available: Option<bool>,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelsQuoteArgs {
    /// A model id from `looptake models list`.
    #[arg(long)]
    model: String,

    /// A resolution or quality the model offers.
    #[arg(long)]
    tier: Option<String>,

    /// Seconds of output, for video. For transcription, seconds of input audio.
    #[arg(long, value_parser = clap::value_parser!(i64).range(1..))]
    seconds: Option<i64>,

    /// Whether sound is generated.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    audio: Option<bool>,

    /// Images, for image models, or tracks, for music.
    #[arg(long, value_parser = clap::value_parser!(i64).range(1..=10))]
    count: Option<i64>,

    /// Characters of text to speak, for speech models.
    #[arg(long, value_parser = clap::value_parser!(i64).range(1..=100_000))]
    characters: Option<i64>,

    /// Pictures sent with the job: references, frames and a picture to edit.
    #[arg(long, value_parser = clap::value_parser!(i64).range(0..))]
    images: Option<i64>,
}

#[derive(Debug, Clone, Subcommand)]
pub enum LabCmd {
    /// Run one prompt on one to six models.
    Run(Box<LabRunArgs>),

    /// A workspace's runs, newest first.
    Runs(LabRunsArgs),

    /// One run and its items.
    Get(PathOnlyArgs),

    /// Run a Brief plan: chained steps, each started when its inputs are ready.
    Plan(Box<LabPlanArgs>),

    /// One plan and the state of each step.
    PlanGet(PathOnlyArgs),

    /// Re-run a draft at its final tier, or upscale it.
    Finish(LabFinishArgs),

    /// Like a take, take the like back, or record a download.
    Mark(LabMarkArgs),

    /// A take's public link, if it has one.
    Link(PathOnlyArgs),

    /// Share a take by link, or change its link.
    Share(ShareArgs),

    /// Revoke a take's public link.
    Unshare(PathOnlyArgs),

    /// Rank the models that can make a shot.
    Advise(LabAdviseArgs),

    /// Write the Director fields and prompt for an idea.
    Compose(LabComposeArgs),

    /// Plan a plain brief into Lab runs.
    Brief(LabBriefArgs),
}

#[derive(Debug, Clone, Args)]
pub struct LabRunArgs {
    #[command(flatten)]
    body: LabRunBody,

    #[command(flatten)]
    wait: WaitArgs,

    #[command(flatten)]
    idempotency: IdempotencyArgs,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LabRunBody {
    /// What the run makes. `voice` and `dub` take speech models, `caption` a transcriber;
    /// `lipsync`, `remix` and `faceswap` take models with that tag; `cutout`, `relight` and
    /// `expand` take image models; `resync` takes a lipsync model. `trim`, `reframe`, `sound`,
    /// `speed`, `grade` and `join` run no model and use nothing.
    #[arg(long, required = true, value_parser = one_of(LAB_RUN_KINDS))]
    kind: String,

    /// The final prompt text. For an avatar, the script; for speech, the text to speak. Voice,
    /// dub and lipsync fill a default; speech with --turns can leave it out.
    #[arg(long)]
    prompt: Option<String>,

    /// One to six model ids. Repeatable, or comma-separated. Music takes one or two; a dub takes
    /// exactly one. Caption and the image tools have a default; the clip tools take none.
    #[arg(long, value_delimiter = ',')]
    models: Option<Vec<String>>,

    /// Run each model at its cheapest tier.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    draft: Option<bool>,

    /// A resolution or quality, used by every model that offers it.
    #[arg(long)]
    tier: Option<String>,

    /// Seconds of video. Required for edit and upscale. Required for voice and dub (the source, 1
    /// to 300), lipsync with --audio-url (the recording, 1 to 120) and resync (the clip, 1 to
    /// 120). For music, the track length.
    #[arg(long, value_parser = clap::value_parser!(i64).range(1..))]
    seconds: Option<i64>,

    /// Such as `9:16`.
    #[arg(long)]
    aspect_ratio: Option<String>,

    /// Set false to turn sound off.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    audio: Option<bool>,

    /// Images per model, for image runs.
    #[arg(long, value_parser = clap::value_parser!(i64).range(1..=10))]
    count: Option<i64>,

    /// The seed, 0 to 2147483647, so a finish can repeat it.
    #[arg(long, value_parser = clap::value_parser!(i64).range(0..=2_147_483_647))]
    seed: Option<i64>,

    /// Reference URLs. Repeatable, or comma-separated.
    #[arg(long, value_delimiter = ',')]
    references: Option<Vec<String>>,

    /// An image the clip starts on. Required for lipsync: the portrait, one face looking at the
    /// camera.
    #[arg(long)]
    first_frame: Option<String>,

    /// An image the clip ends on.
    #[arg(long)]
    last_frame: Option<String>,

    /// The clip an edit, an upscale, a voice change, a dub, a caption run, a remix or a face swap
    /// works on.
    #[arg(long)]
    source_video_url: Option<String>,

    /// The recording a voice change or a dub works on. Send this or --source-video-url.
    #[arg(long)]
    source_audio_url: Option<String>,

    /// The language spoken in the source, for voice and dub. Default: detected.
    #[arg(long, value_parser = language_tags())]
    source_language: Option<String>,

    /// A stock voice id, for speech, voice and dub. Models that do not list it use their default.
    #[arg(long)]
    voice: Option<String>,

    /// A voice per model, for speech and voice, as JSON or @file:
    /// `{"elevenlabs/eleven-v4":"sarah"}`.
    #[arg(long)]
    voices: Option<JsonSource>,

    /// Delivery, for speech and voice: tone, pace, emotion. Up to 500 characters.
    #[arg(long)]
    instructions: Option<String>,

    /// A recording of one speaker, 10 to 30 seconds, to clone, for speech and voice. Not with
    /// --voice or --voices.
    #[arg(long)]
    voice_url: Option<String>,

    /// A dialogue, for speech, as JSON or @file: 2 to 40 turns
    /// `{speaker, text, voice?, instructions?}`. Every model must have `multiSpeaker`.
    #[arg(long)]
    turns: Option<JsonSource>,

    /// Target languages, for dub: 1 to 6 tags, one item each. Repeatable, or comma-separated.
    #[arg(long, value_delimiter = ',', value_parser = language_tags())]
    languages: Option<Vec<String>>,

    /// For dub: speak in the original speaker's voice. Default: on when the model can clone and
    /// no --voice is set.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    clone_voice: Option<bool>,

    /// For dub: burn subtitles in the target language into the clip. Needs --source-video-url.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    subtitles: Option<bool>,

    /// For music: genre and instruments, such as `lo-fi hip hop, warm Rhodes`.
    #[arg(long)]
    style: Option<String>,

    /// For music: the tempo, 40 to 240 beats per minute.
    #[arg(long, value_parser = clap::value_parser!(i64).range(40..=240))]
    bpm: Option<i64>,

    /// For music: the key, such as `A minor`. Sent as `key`: --key is the API key.
    #[arg(long = "music-key")]
    #[serde(rename = "key")]
    music_key: Option<String>,

    /// For lipsync and resync: the recording the face speaks, 1 to 120 seconds. Send this or
    /// --script.
    #[arg(long)]
    audio_url: Option<String>,

    /// Required for resync with --audio-url: the recording's length, 1 to 120 seconds.
    #[arg(long, value_parser = clap::value_parser!(i64).range(1..=120))]
    audio_seconds: Option<i64>,

    /// For lipsync and resync, in place of --audio-url: words --speech-model says first, up to
    /// 1,800 characters.
    #[arg(long)]
    script: Option<String>,

    /// For lipsync and resync with --script: the speech model. Default: `elevenlabs/eleven-v4`.
    #[arg(long)]
    speech_model: Option<String>,

    /// For resync: the time of the frame to animate, in seconds. Default: the frame Looptake
    /// picks.
    #[arg(long)]
    frame_seconds: Option<f64>,

    /// For dub: re-animate the speaker to each language from one frame of the clip. One person
    /// talking, up to 120 seconds.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    resync_lips: Option<bool>,

    /// For caption: the look, as JSON or @file: `{"style":"pop","position":"bottom","size":"m"}`,
    /// with `color` and `accent` as `#rrggbb`.
    #[arg(long)]
    captions: Option<JsonSource>,

    /// For caption: edited lines to burn for nothing, as JSON or @file:
    /// `[{"start":0.2,"end":1.2,"text":"Hello there."}]`. Start from an item's `transcript.lines`.
    #[arg(long)]
    lines: Option<JsonSource>,

    /// Required for remix: `motion` (the character in --references performs the clip) or `swap`
    /// (--prompt says what to put in). Required for sound: `extract` (an MP3) or `remove`.
    #[arg(long, value_parser = one_of(LAB_MODES))]
    mode: Option<String>,

    /// Required for faceswap: "I have the right to use this face. I will not use it to
    /// impersonate or mislead anyone."
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    consent: Option<bool>,

    /// Required for trim: where the cut starts, in seconds.
    #[arg(long)]
    start: Option<f64>,

    /// Required for trim: where the cut ends, in seconds. At least 0.5 after --start.
    #[arg(long)]
    end: Option<f64>,

    /// For reframe: `crop` (the default) or `pad` (the whole clip over a blurred fill).
    #[arg(long, value_parser = one_of(REFRAME_FITS))]
    fit: Option<String>,

    /// For reframe with --fit crop: where across the clip the frame sits, 0 (left) to 1 (right).
    #[arg(long)]
    position: Option<f64>,

    /// Required for speed: 0.5 to 2 times as fast. The sound keeps its pitch.
    #[arg(long)]
    speed: Option<f64>,

    /// Required for grade: a colour preset. For relight: a light.
    #[arg(long, value_parser = one_of(LAB_PRESETS))]
    preset: Option<String>,

    /// Required for join: 2 to 10 clip URLs in the order they play. Repeatable, or
    /// comma-separated.
    #[arg(long, value_delimiter = ',')]
    clips: Option<Vec<String>>,

    /// For join with --audio-url: end each clip on a beat of the track, so every cut lands on
    /// the music.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    on_beat: Option<bool>,

    /// Required for cutout, relight and expand: the picture to work on.
    #[arg(long)]
    source_image_url: Option<String>,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LabRunsArgs {
    /// The `nextCursor` of the page before. With it, `--page` is ignored.
    #[arg(long)]
    cursor: Option<String>,

    /// Run kinds, separated by commas.
    #[arg(long)]
    kind: Option<String>,

    /// Runs with an item on this catalog model.
    #[arg(long)]
    model: Option<String>,

    /// Started at or after this time, ISO 8601.
    #[arg(long)]
    from: Option<String>,

    /// Started before this time, ISO 8601.
    #[arg(long)]
    to: Option<String>,

    /// Only runs whose every item failed, or (false) hide them.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    failed: Option<bool>,

    /// Runs with a liked item, or with none.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    liked: Option<bool>,

    /// Runs with a downloaded item, or with none.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    downloaded: Option<bool>,

    /// Words to find in the prompt.
    #[arg(long)]
    search: Option<String>,

    #[command(flatten)]
    #[serde(flatten)]
    page: Pagination,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Args)]
pub struct LabFinishArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    body: LabFinishBody,

    #[command(flatten)]
    wait: WaitArgs,

    #[command(flatten)]
    idempotency: IdempotencyArgs,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LabFinishBody {
    /// The tier to finish at. Default: the model's highest.
    #[arg(long)]
    tier: Option<String>,

    /// Send the clip to the upscale model instead.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    upscale: Option<bool>,
}

#[derive(Debug, Clone, Args)]
pub struct LabMarkArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    body: LabMarkBody,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LabMarkBody {
    /// Like the take, or take the like back.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    liked: Option<bool>,

    /// Record a download now.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    downloaded: Option<bool>,
}

/// A take or an asset, and what its public page shows.
#[derive(Debug, Clone, Args)]
pub struct ShareArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    body: ShareBody,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareBody {
    /// The title the page shows.
    #[arg(long)]
    title: Option<String>,

    /// Whether the page shows the prompt.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    show_prompt: Option<bool>,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LabAdviseArgs {
    /// The shot, in your words.
    #[arg(long)]
    prompt: String,

    /// What the shot needs.
    #[arg(long, value_parser = one_of(ADVISE_KINDS))]
    kind: Option<String>,

    /// Length in seconds.
    #[arg(long, value_parser = clap::value_parser!(i64).range(1..))]
    seconds: Option<i64>,

    /// A resolution or quality the shot needs.
    #[arg(long)]
    tier: Option<String>,

    /// How many references the shot attaches.
    #[arg(long, value_parser = clap::value_parser!(i64).range(0..))]
    references: Option<i64>,

    /// Set when the shot needs sound.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    audio: Option<bool>,

    /// The most one job should cost, in USD.
    #[arg(long)]
    budget_usd: Option<f64>,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LabComposeArgs {
    /// The idea, in one line. Required unless --prompt and --notes revise a take.
    #[arg(long, required_unless_present = "notes")]
    idea: Option<String>,

    /// Which Director form to write.
    #[arg(long, value_parser = one_of(DIRECTOR_KINDS))]
    kind: Option<String>,

    /// The chosen look's prompt text.
    #[arg(long)]
    look: Option<String>,

    /// Camera move prompt texts. Repeatable.
    #[arg(long)]
    moves: Option<Vec<String>>,

    /// Camera moves and Director controls by id as JSON, `{"moves":["dolly-zoom"],"lens":"anamorphic"}`,
    /// or `@file`. `apps camera-moves` lists them.
    #[arg(long)]
    director: Option<JsonSource>,

    /// Attached cast as JSON, `[{"label":"A","description":"…"}]`, or `@file`.
    #[arg(long)]
    cast: Option<JsonSource>,

    /// The clip length the beats fit.
    #[arg(long, value_parser = clap::value_parser!(i64).range(1..))]
    seconds: Option<i64>,

    /// With --notes: the prompt of the take to do again.
    #[arg(long, requires = "notes")]
    prompt: Option<String>,

    /// With --prompt: what to change in the take.
    #[arg(long, requires = "prompt")]
    notes: Option<String>,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Args)]
pub struct LabPlanArgs {
    #[command(flatten)]
    body: LabPlanBody,

    #[command(flatten)]
    wait: WaitArgs,

    #[command(flatten)]
    idempotency: IdempotencyArgs,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LabPlanBody {
    /// What the plan makes, in a few words.
    #[arg(long)]
    title: String,

    /// The steps in order as JSON, `[{"tool":"video","from":[],"settings":{…}}]`, or `@file`.
    /// `from` names earlier steps by number; the first step is 1.
    #[arg(long)]
    steps: JsonSource,

    /// What the plan builds on as JSON, `[{"kind":"trend","id":"…","label":"…"}]`, or `@file`.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    sources: Option<JsonSource>,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Args)]
pub struct LabBriefArgs {
    /// The brief in plain words, sent as the last customer turn.
    #[arg(long)]
    say: Option<String>,

    /// The conversation as JSON, `[{"role":"user","content":"…"}]`, or `@file`. --say adds a
    /// customer turn at the end.
    #[arg(long)]
    messages: Option<JsonSource>,

    #[command(flatten)]
    workspace: WorkspaceArg,
}

/// The body of `POST /lab/brief`.
#[derive(Serialize)]
struct BriefBody<'a> {
    messages: Vec<Value>,
    #[serde(flatten)]
    workspace: &'a WorkspaceArg,
}

impl LabBriefArgs {
    /// The conversation with `--say` as its last turn.
    fn turns(&self) -> Result<Vec<Value>, CliError> {
        let mut turns = match self.messages.as_ref().and_then(JsonSource::value) {
            None => Vec::new(),
            Some(Value::Array(list)) => list.clone(),
            Some(_) => {
                return Err(CliError::usage("--messages must be a JSON array")
                    .with_hint(r#"[{"role":"user","content":"…"}]"#));
            }
        };
        if let Some(say) = self
            .say
            .as_deref()
            .map(str::trim)
            .filter(|say| !say.is_empty())
        {
            turns.push(serde_json::json!({ "role": "user", "content": say }));
        }
        if turns.is_empty() {
            return Err(CliError::usage("a brief needs words")
                .with_hint("Pass --say \"…\", or --messages with the conversation as JSON."));
        }
        Ok(turns)
    }
}

#[derive(Debug, Clone, Subcommand)]
pub enum AppsCmd {
    /// The one-click apps this instance can run.
    List(AppsListArgs),

    /// The effects this instance can run.
    Effects(AppsListArgs),

    /// One app or effect, and why it is hidden when it is.
    Get(PathOnlyArgs),

    /// Run an app or an effect as one Lab plan.
    Run(Box<AppsRunArgs>),

    /// The camera moves and the Director controls.
    #[command(name = "camera-moves")]
    CameraMoves,
}

#[derive(Debug, Clone, Args, Serialize)]
pub struct AppsListArgs {
    /// Also list what this instance cannot run yet.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    #[serde(skip_serializing_if = "Option::is_none")]
    all: Option<bool>,
}

#[derive(Debug, Clone, Args)]
pub struct AppsRunArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    body: AppsRunBody,

    #[command(flatten)]
    wait: WaitArgs,

    #[command(flatten)]
    idempotency: IdempotencyArgs,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppsRunBody {
    /// One string per input key as JSON, `{"photo":"https://…"}`, or `@file`.
    #[arg(long)]
    inputs: JsonSource,

    /// The length of the clip input, in seconds, for an app that takes a clip.
    #[arg(long, value_parser = clap::value_parser!(i64).range(1..))]
    #[serde(skip_serializing_if = "Option::is_none")]
    seconds: Option<i64>,

    /// I have the right to use this face. I will not use it to impersonate or mislead anyone.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    #[serde(skip_serializing_if = "Option::is_none")]
    consent: Option<bool>,

    /// Run the picture and video steps at their cheapest tier.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    #[serde(skip_serializing_if = "Option::is_none")]
    draft: Option<bool>,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Subcommand)]
pub enum LooksCmd {
    /// The workspace's saved looks.
    List(WorkspaceOnlyArgs),

    /// Save a look.
    Create(LooksCreateArgs),

    /// Delete a saved look.
    Delete(PathOnlyArgs),

    /// Write and save a look from a reference image.
    #[command(name = "from-image")]
    FromImage(LooksFromImageArgs),
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceOnlyArgs {
    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LooksCreateArgs {
    /// What the look is called.
    #[arg(long)]
    name: String,

    /// One line to recognise it by.
    #[arg(long)]
    summary: Option<String>,

    /// The text added to each prompt.
    #[arg(long)]
    prompt: String,

    /// Hex colours. Repeatable, or comma-separated.
    #[arg(long, value_delimiter = ',')]
    palette: Option<Vec<String>>,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LooksFromImageArgs {
    /// A public image URL.
    #[arg(long)]
    image_url: String,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

// ── productions and series ──

#[derive(Debug, Clone, Subcommand)]
pub enum ProductionsCmd {
    /// The templates and their defaults.
    Templates,

    /// A workspace's productions, newest change first.
    List(ProductionsListArgs),

    /// Start a production from an idea; the script stage starts at once.
    Create(Box<ProductionsCreateArgs>),

    /// One production: its stages, script, storyboard, takes, edit, render and review.
    Get(PathOnlyArgs),

    /// Edit the settings, the script or the storyboard, with the revision you read.
    Update(Box<ProductionsUpdateArgs>),

    /// Delete a production.
    Delete(PathOnlyArgs),

    /// Run a stage, or run it again with notes.
    Run(ProductionsRunArgs),

    /// Approve a stage that waits; the next one starts.
    Approve(ProductionsStageArgs),

    /// Cancel the stage that is queued or running.
    Cancel(PathOnlyArgs),

    /// One more take of a shot, a line, the music or a cast sheet.
    Retake(ProductionsRetakeArgs),

    /// Choose a take that succeeded.
    Pick(ProductionsPickArgs),

    /// The edit: tracks, length and caption words.
    Timeline(PathOnlyArgs),

    /// Replace the edit, with the revision you read.
    Edit(ProductionsEditArgs),

    /// The render's files and the production as JSON.
    Export(PathOnlyArgs),

    /// Post the render through ViceVox.
    Publish(ProductionsPublishArgs),
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductionsListArgs {
    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,

    /// Only the episodes of this series.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    series_id: Option<String>,

    /// Only productions in this status.
    #[arg(long, value_parser = one_of(&["idle", "running", "approval", "failed", "done", "published"]))]
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<String>,

    /// How many to return, 1 to 100.
    #[arg(long, value_parser = clap::value_parser!(i64).range(1..=100))]
    #[serde(skip_serializing_if = "Option::is_none")]
    limit: Option<i64>,
}

#[derive(Debug, Clone, Args)]
pub struct ProductionsCreateArgs {
    #[command(flatten)]
    body: ProductionsCreateBody,

    #[command(flatten)]
    idempotency: IdempotencyArgs,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductionsCreateBody {
    /// What it is called.
    #[arg(long)]
    title: String,

    /// A template. `productions templates` has the length and the stages of each.
    #[arg(long, value_parser = production_templates())]
    template: String,

    /// The idea in your own words.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    idea: Option<String>,

    /// A script to shoot as it is.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    script: Option<String>,

    /// A video to remake: its shape, not its words.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    reference_url: Option<String>,

    /// The frame: 9:16, 16:9, 1:1 or 4:5.
    #[arg(long, value_parser = one_of(&["9:16", "16:9", "1:1", "4:5"]))]
    #[serde(skip_serializing_if = "Option::is_none")]
    aspect: Option<String>,

    /// The length to aim for, 5 to 600 seconds.
    #[arg(long, value_parser = clap::value_parser!(i64).range(5..=600))]
    #[serde(skip_serializing_if = "Option::is_none")]
    seconds: Option<i64>,

    /// The language of the lines, such as `en`.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    language: Option<String>,

    /// Look text added to every picture and video prompt.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    look: Option<String>,

    /// The default camera move, by preset id.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    camera: Option<String>,

    /// Make every take at its model's cheapest tier.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    #[serde(skip_serializing_if = "Option::is_none")]
    draft: Option<bool>,

    /// Element ids to cast. Repeatable, or comma-separated.
    #[arg(long, value_delimiter = ',')]
    #[serde(skip_serializing_if = "Option::is_none")]
    cast: Option<Vec<String>>,

    /// Make it the next episode of this series.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    series_id: Option<String>,

    /// Stage gates as JSON, `{"storyboard":"auto"}`, or `@file`.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    gates: Option<JsonSource>,

    /// Queue the script stage now. Defaults to true.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    #[serde(skip_serializing_if = "Option::is_none")]
    start: Option<bool>,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Args)]
pub struct ProductionsUpdateArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    body: ProductionsUpdateBody,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductionsUpdateBody {
    /// The revision you read.
    #[arg(long)]
    revision: i64,

    /// A new title.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,

    /// Stage gates as JSON or `@file`.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    gates: Option<JsonSource>,

    /// Burn in captions from the voice.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    #[serde(skip_serializing_if = "Option::is_none")]
    captions: Option<bool>,

    /// Make a music bed.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    #[serde(skip_serializing_if = "Option::is_none")]
    music: Option<bool>,

    /// Make takes at the cheapest tier.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    #[serde(skip_serializing_if = "Option::is_none")]
    draft: Option<bool>,

    /// Look text; empty clears it.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    look: Option<String>,

    /// The default camera move; empty clears it.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    camera: Option<String>,

    /// The whole script as JSON or `@file`.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    script: Option<JsonSource>,

    /// The whole storyboard as JSON or `@file`.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    storyboard: Option<JsonSource>,
}

#[derive(Debug, Clone, Args)]
pub struct ProductionsStageArgs {
    #[command(flatten)]
    path: PathId,

    /// The stage: script, cast, storyboard, shots, sound, edit, render or review.
    #[arg(value_name = "STAGE", value_parser = one_of(PRODUCTION_STAGES))]
    stage: Option<String>,

    #[command(flatten)]
    wait: WaitArgs,

    #[command(flatten)]
    idempotency: IdempotencyArgs,
}

impl ProductionsStageArgs {
    fn stage(&self, usage: &str) -> Result<&str, CliError> {
        self.stage.as_deref().ok_or_else(|| {
            CliError::usage("missing <stage>")
                .with_hint(format!("Usage: looptake {usage} <id> <stage>"))
        })
    }
}

/// The stages a person runs or approves.
const PRODUCTION_STAGES: &[&str] = &[
    "script",
    "cast",
    "storyboard",
    "shots",
    "sound",
    "edit",
    "render",
    "review",
];

#[derive(Debug, Clone, Args)]
pub struct ProductionsRunArgs {
    #[command(flatten)]
    stage: ProductionsStageArgs,

    #[command(flatten)]
    body: ProductionsRunBody,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductionsRunBody {
    /// What to change.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    notes: Option<String>,
}

#[derive(Debug, Clone, Args)]
pub struct ProductionsRetakeArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    body: ProductionsRetakeBody,

    #[command(flatten)]
    wait: WaitArgs,

    #[command(flatten)]
    idempotency: IdempotencyArgs,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductionsRetakeBody {
    /// The shot, line or cast member id, or the production id for the music.
    #[arg(long)]
    owner: String,

    /// What to make again.
    #[arg(long, value_parser = one_of(&["sheet", "frame", "video", "voice", "music"]))]
    purpose: String,

    /// A new prompt for a frame, video, sheet or the music.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    prompt: Option<String>,
}

#[derive(Debug, Clone, Args)]
pub struct ProductionsPickArgs {
    #[command(flatten)]
    path: PathId,

    /// The take id.
    #[arg(value_name = "TAKE")]
    take: Option<String>,
}

#[derive(Debug, Clone, Args)]
pub struct ProductionsEditArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    body: ProductionsEditBody,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductionsEditBody {
    /// The revision you read.
    #[arg(long)]
    revision: i64,

    /// The timeline as JSON or `@file`, as `productions timeline` prints it.
    #[arg(long)]
    timeline: JsonSource,
}

#[derive(Debug, Clone, Args)]
pub struct ProductionsPublishArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    body: ProductionsPublishBody,

    #[command(flatten)]
    wait: WaitArgs,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductionsPublishBody {
    /// Connected account ids. Repeatable, or comma-separated.
    #[arg(long, value_delimiter = ',', required = true)]
    accounts: Vec<String>,

    /// The post's caption.
    #[arg(long)]
    caption: String,

    /// Hashtags, with or without `#`. Repeatable, or comma-separated.
    #[arg(long, value_delimiter = ',')]
    #[serde(skip_serializing_if = "Option::is_none")]
    hashtags: Option<Vec<String>>,

    /// When to publish, as an ISO 8601 instant. Omit to publish when ready.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    at: Option<String>,

    /// The timezone `at` is shown in.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    timezone: Option<String>,

    /// The made-for-kids declaration.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    #[serde(skip_serializing_if = "Option::is_none")]
    made_for_kids: Option<bool>,
}

#[derive(Debug, Clone, Subcommand)]
pub enum SeriesCmd {
    /// A workspace's series and their bibles.
    List(WorkspaceOnlyArgs),

    /// Start a series with its bible.
    Create(SeriesCreateArgs),

    /// A series, its bible and its episodes.
    Get(PathOnlyArgs),

    /// Change a series' title or bible.
    Update(SeriesUpdateArgs),
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SeriesCreateArgs {
    /// The series' name.
    #[arg(long)]
    title: String,

    /// The bible as JSON or `@file`: `{"premise":"…","runningJokes":[…]}`.
    #[arg(long)]
    bible: JsonSource,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Args)]
pub struct SeriesUpdateArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    body: SeriesUpdateBody,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SeriesUpdateBody {
    /// A new name.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,

    /// The whole bible as JSON or `@file`.
    #[arg(long)]
    #[serde(skip_serializing_if = "Option::is_none")]
    bible: Option<JsonSource>,
}

#[derive(Debug, Clone, Subcommand)]
pub enum ElementsCmd {
    /// The workspace's elements, newest first.
    List(ElementsListArgs),
    /// One element at its current version.
    Get(PathOnlyArgs),
    /// Save an element.
    Create(ElementsCreateArgs),
    /// Edit an element: a content change writes the next version.
    Edit(ElementsEditArgs),
    /// Delete an element and every version.
    Delete(PathOnlyArgs),
    /// An element's versions, newest first.
    Versions(PathOnlyArgs),
    /// One version of an element.
    Version(ElementsVersionArgs),
    /// Add a picture or a succeeded Lab take to an element.
    #[command(name = "add-image")]
    AddImage(ElementsAddImageArgs),
    /// Record a consent decision for a real person's element.
    Consent(ElementsConsentArgs),
    /// What a prompt's @mentions become, without running anything.
    Resolve(ElementsResolveArgs),
    /// The cast builder's menus.
    Builder,
    /// Looptake's original starter characters.
    Starters,
    /// Copy a starter character into the workspace.
    #[command(name = "copy-starter")]
    CopyStarter(ElementsCopyStarterArgs),
    /// Design an original element from a sentence.
    #[command(name = "from-prompt")]
    FromPrompt(ElementsFromPromptArgs),
    /// Build an identity pack from 1 to 20 photos.
    #[command(name = "from-photos")]
    FromPhotos(ElementsFromPhotosArgs),
    /// Make a product element from its page.
    #[command(name = "from-product")]
    FromProduct(ElementsFromProductArgs),
    /// Propose the elements a script needs.
    #[command(name = "from-script")]
    FromScript(ElementsFromScriptArgs),
    /// Score how close a take is to an element's identity.
    Check(ElementsCheckArgs),
    /// Cast an invented character from the builder's menus and render its model sheet.
    Cast(ElementsCastArgs),
    /// Render an element's model sheet.
    Sheet(ElementsSheetArgs),
    /// Speak a line in an element's voice.
    #[command(name = "voice-preview")]
    VoicePreview(ElementsVoiceArgs),
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElementsListArgs {
    /// Only this kind.
    #[arg(long, value_parser = element_kind_values())]
    kind: Option<String>,

    /// Matches handle, name, description and tags.
    #[arg(long)]
    q: Option<String>,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElementsCreateArgs {
    /// What it is.
    #[arg(long, required = true, value_parser = element_kind_values())]
    kind: String,

    /// The name a prompt writes in place of the mention.
    #[arg(long)]
    name: String,

    /// How a prompt calls it, without the @.
    #[arg(long)]
    handle: Option<String>,

    /// The text a prompt receives where the element is mentioned.
    #[arg(long)]
    description: Option<String>,

    /// How a character talks and behaves.
    #[arg(long)]
    persona: Option<String>,

    /// Words to find it by. Repeatable, or comma-separated.
    #[arg(long, value_delimiter = ',')]
    tags: Option<Vec<String>>,

    /// `[{"url":"…","view":"front"}]`, @file or @- for stdin.
    #[arg(long)]
    images: Option<JsonSource>,

    /// `{"model":"…","voice":"…"}` or `{"sampleUrl":"…"}`, @file or @- for stdin.
    #[arg(long)]
    voice: Option<JsonSource>,

    /// Hex colours, for a style. Repeatable, or comma-separated.
    #[arg(long, value_delimiter = ',')]
    palette: Option<Vec<String>>,

    /// For a character or a voice: `synthetic`, or `real_person` with --consent.
    #[arg(long, value_parser = subject_kind_values())]
    subject: Option<String>,

    /// For a real person: `{subjectName, statement, artefact}`, @file or @- for stdin.
    #[arg(long)]
    consent: Option<JsonSource>,

    /// What this version is.
    #[arg(long)]
    note: Option<String>,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Args)]
pub struct ElementsEditArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    body: ElementsEditBody,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElementsEditBody {
    /// A new handle.
    #[arg(long)]
    handle: Option<String>,

    /// The name.
    #[arg(long)]
    name: Option<String>,

    /// The text a prompt receives.
    #[arg(long)]
    description: Option<String>,

    /// How it talks and behaves.
    #[arg(long)]
    persona: Option<String>,

    /// All tags. Repeatable, or comma-separated.
    #[arg(long, value_delimiter = ',')]
    tags: Option<Vec<String>>,

    /// All images, as JSON, @file or @- for stdin.
    #[arg(long)]
    images: Option<JsonSource>,

    /// The voice, as JSON, @file or @- for stdin.
    #[arg(long)]
    voice: Option<JsonSource>,

    /// Hex colours, for a style.
    #[arg(long, value_delimiter = ',')]
    palette: Option<Vec<String>>,

    /// Copy this version's content into a new version.
    #[arg(long)]
    restore_version: Option<i64>,

    /// What changed.
    #[arg(long)]
    note: Option<String>,

    /// The version you edited. A newer current version is a 409.
    #[arg(long)]
    based_on: Option<i64>,
}

#[derive(Debug, Clone, Args)]
pub struct ElementsVersionArgs {
    #[command(flatten)]
    path: PathId,

    /// The version number.
    #[arg(value_name = "VERSION")]
    version: Option<u32>,
}

#[derive(Debug, Clone, Args)]
pub struct ElementsAddImageArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    body: ElementsAddImageBody,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElementsAddImageBody {
    /// A picture URL. Or --item-id.
    #[arg(long)]
    url: Option<String>,

    /// A succeeded Lab item: its first picture.
    #[arg(long)]
    item_id: Option<String>,

    /// What it shows. Default: sheet.
    #[arg(long, value_parser = element_view_values())]
    view: Option<String>,

    /// What it shows when the view does not say.
    #[arg(long)]
    label: Option<String>,

    /// Remove the other images of this view.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    replace: Option<bool>,
}

#[derive(Debug, Clone, Args)]
pub struct ElementsConsentArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    body: InfluencersConsentBody,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElementsResolveArgs {
    /// The prompt, with mentions.
    #[arg(long)]
    prompt: String,

    /// The run's models. Repeatable, or comma-separated.
    #[arg(long, value_delimiter = ',')]
    models: Option<Vec<String>>,

    /// Without --models: the default model of this kind.
    #[arg(long, value_parser = one_of(RESOLVE_KINDS))]
    kind: Option<String>,

    /// Pictures you attach already. Repeatable, or comma-separated.
    #[arg(long, value_delimiter = ',')]
    references: Option<Vec<String>>,

    /// Handle to version, `{"mina":2}`, @file or @- for stdin.
    #[arg(long)]
    pins: Option<JsonSource>,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Args)]
pub struct ElementsCopyStarterArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    body: ElementsCopyStarterBody,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElementsCopyStarterBody {
    /// A handle of your own.
    #[arg(long)]
    handle: Option<String>,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElementsFromPromptArgs {
    /// The idea.
    #[arg(long)]
    prompt: String,

    /// The kind. Default: the model picks.
    #[arg(long, value_parser = one_of(PROMPT_ELEMENT_KINDS))]
    kind: Option<String>,

    /// A handle of your own.
    #[arg(long)]
    handle: Option<String>,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElementsFromPhotosArgs {
    /// Public picture URLs. Repeatable, or comma-separated.
    #[arg(long, required = true, value_delimiter = ',')]
    photos: Vec<String>,

    /// The name.
    #[arg(long)]
    name: String,

    /// What the photos show. Default: character.
    #[arg(long, value_parser = one_of(PHOTO_ELEMENT_KINDS))]
    kind: Option<String>,

    /// A handle of your own.
    #[arg(long)]
    handle: Option<String>,

    /// For a character: `synthetic`, or `real_person` with --consent.
    #[arg(long, value_parser = subject_kind_values())]
    subject: Option<String>,

    /// For a real person, as JSON, @file or @- for stdin.
    #[arg(long)]
    consent: Option<JsonSource>,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Args)]
pub struct ElementsFromProductArgs {
    #[command(flatten)]
    body: ElementsFromProductBody,

    #[command(flatten)]
    wait: WaitArgs,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElementsFromProductBody {
    /// The product page.
    #[arg(long)]
    url: String,

    /// The name. Default: the page's title.
    #[arg(long)]
    name: Option<String>,

    /// A handle of your own.
    #[arg(long)]
    handle: Option<String>,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElementsFromScriptArgs {
    /// The script, @file or @- for stdin.
    #[arg(long)]
    script: TextSource,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Args)]
pub struct ElementsCheckArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    body: ElementsCheckBody,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElementsCheckBody {
    /// The take, or a frame of it.
    #[arg(long)]
    image_url: String,
}

#[derive(Debug, Clone, Args)]
pub struct ElementsCastArgs {
    #[command(flatten)]
    body: ElementsCastBody,

    #[command(flatten)]
    wait: WaitArgs,

    #[command(flatten)]
    idempotency: IdempotencyArgs,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElementsCastBody {
    /// The character's name, printed on the sheet.
    #[arg(long)]
    name: String,

    /// Menu choices, `{"style":"clay","look":"feminine"}`, @file or @- for stdin.
    #[arg(long)]
    brief: Option<JsonSource>,

    /// A handle of your own.
    #[arg(long)]
    handle: Option<String>,

    /// An image model id.
    #[arg(long)]
    model: Option<String>,

    /// The model's tier.
    #[arg(long)]
    tier: Option<String>,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Args)]
pub struct ElementsSheetArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    body: ElementsSheetBody,

    #[command(flatten)]
    wait: WaitArgs,

    #[command(flatten)]
    idempotency: IdempotencyArgs,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElementsSheetBody {
    /// An image model id.
    #[arg(long)]
    model: Option<String>,

    /// The model's tier.
    #[arg(long)]
    tier: Option<String>,

    /// A style id from `elements builder`.
    #[arg(long)]
    style: Option<String>,
}

#[derive(Debug, Clone, Args)]
pub struct ElementsVoiceArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    body: ElementsVoiceBody,

    #[command(flatten)]
    wait: WaitArgs,

    #[command(flatten)]
    idempotency: IdempotencyArgs,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElementsVoiceBody {
    /// What to say. Default: the element says its name.
    #[arg(long)]
    text: Option<String>,

    /// For a recording: the cloning model.
    #[arg(long)]
    model: Option<String>,
}

#[derive(Debug, Clone, Subcommand)]
pub enum WebhooksCmd {
    /// List webhook endpoints.
    List,

    /// Register a webhook endpoint.
    Create(WebhooksCreateArgs),

    /// Correct an endpoint, or switch it back on.
    Update(WebhooksUpdateArgs),

    /// Remove a webhook endpoint.
    Delete(PathOnlyArgs),
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebhooksCreateArgs {
    /// Where to POST the event.
    #[arg(long)]
    url: String,

    /// Which events to send. Repeatable, or comma-separated.
    #[arg(long, required = true, value_delimiter = ',', value_parser = one_of(WEBHOOK_EVENTS))]
    events: Vec<String>,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Args)]
pub struct WebhooksUpdateArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    body: WebhooksUpdateBody,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebhooksUpdateBody {
    /// A new HTTPS URL to POST to.
    #[arg(long)]
    url: Option<String>,

    /// The complete new event list. Repeatable, or comma-separated.
    ///
    /// Replaces rather than merges. `Option` so an unmentioned list is absent, not an empty array
    /// the API refuses.
    #[arg(long, value_delimiter = ',', value_parser = one_of(WEBHOOK_EVENTS))]
    events: Option<Vec<String>>,

    /// Whether to deliver to this endpoint. `true` also clears a disablement.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    active: Option<bool>,
}

// ── AI providers ──

#[derive(Debug, Clone, Subcommand)]
pub enum ProvidersCmd {
    /// List the provider kinds, the connections and the default models.
    List(ProvidersScopeArgs),

    /// Add a provider connection and test it.
    Add(ProvidersAddArgs),

    /// Change a connection: label, key, address, settings, on or off, position.
    Update(ProvidersUpdateArgs),

    /// Remove a connection, its routes and the models added on it.
    Remove(ProvidersPathArgs),

    /// Test a connection with one cheap call.
    Test(ProvidersPathArgs),

    /// Show the connections a model runs on, in the order they are tried.
    Routes(ProvidersRoutesArgs),

    /// Set the order a model runs on your connections.
    SetRoutes(ProvidersSetRoutesArgs),

    /// Choose the instance's model for a role.
    Default(ProvidersDefaultArgs),

    /// Add a provider's own model to the catalog.
    AddModel(ProvidersAddModelArgs),

    /// Remove a model added on one of your connections.
    RemoveModel(ProvidersRemoveModelArgs),
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProvidersScopeArgs {
    /// Whose connections: your team's, or the instance's (a platform admin only).
    #[arg(long, value_parser = one_of(PROVIDER_SCOPES))]
    scope: Option<String>,
}

#[derive(Debug, Clone, Args)]
pub struct ProvidersPathArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    query: ProvidersScopeArgs,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProvidersAddArgs {
    /// Whose connection: your team's, or the instance's (a platform admin only).
    #[arg(long, value_parser = one_of(PROVIDER_SCOPES))]
    scope: Option<String>,

    /// The provider.
    #[arg(long, value_parser = provider_kind_values())]
    kind: String,

    /// A name for the connection, unique for its owner.
    #[arg(long)]
    label: Option<String>,

    /// The provider's API key. `--key` is this CLI's own key.
    #[arg(long)]
    #[serde(rename = "key")]
    provider_key: Option<String>,

    /// The server's address, for an instance connection.
    #[arg(long)]
    base_url: Option<String>,

    /// Settings for an OpenAI-compatible server, as JSON.
    #[arg(long)]
    settings: Option<JsonSource>,
}

#[derive(Debug, Clone, Args)]
pub struct ProvidersUpdateArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    query: ProvidersScopeArgs,

    #[command(flatten)]
    body: ProvidersUpdateBody,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProvidersUpdateBody {
    /// A new name.
    #[arg(long)]
    label: Option<String>,

    /// A new key. `--key` is this CLI's own key.
    #[arg(long)]
    #[serde(rename = "key")]
    provider_key: Option<String>,

    /// A new address. Empty returns to the provider's default.
    #[arg(long)]
    base_url: Option<String>,

    /// New settings, as JSON, replacing the old.
    #[arg(long)]
    settings: Option<JsonSource>,

    /// Run new jobs here or not.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true", value_parser = boolish!())]
    enabled: Option<bool>,

    /// The place in the default route order.
    #[arg(long, value_parser = clap::value_parser!(i32).range(0..=10_000))]
    position: Option<i32>,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProvidersRoutesArgs {
    /// A model id from `looptake models list`.
    #[arg(long)]
    model: String,

    /// Whose connections: your team's, or the instance's (a platform admin only).
    #[arg(long, value_parser = one_of(PROVIDER_SCOPES))]
    scope: Option<String>,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProvidersSetRoutesArgs {
    /// Whose connections: your team's, or the instance's (a platform admin only).
    #[arg(long, value_parser = one_of(PROVIDER_SCOPES))]
    scope: Option<String>,

    /// A model id from `looptake models list`.
    #[arg(long)]
    model: String,

    /// The routes, first tried first, as JSON: each `{connectionId, enabled?, upstream?}`.
    #[arg(long)]
    routes: JsonSource,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProvidersDefaultArgs {
    /// What the model is for.
    #[arg(long, value_parser = model_role_values())]
    role: String,

    /// A model id, or none for the automatic choice.
    #[arg(long)]
    model: Option<String>,
}

#[derive(Debug, Clone, Args)]
pub struct ProvidersAddModelArgs {
    #[command(flatten)]
    path: PathId,

    #[command(flatten)]
    body: ProvidersAddModelBody,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProvidersAddModelBody {
    /// Whose connection: your team's, or the instance's (a platform admin only).
    #[arg(long, value_parser = one_of(PROVIDER_SCOPES))]
    scope: Option<String>,

    /// Lowercase letters, digits, dots, dashes or underscores; the id is `custom/<slug>`.
    #[arg(long)]
    slug: String,

    /// The name shown in the app.
    #[arg(long)]
    name: Option<String>,

    /// What the model makes.
    #[arg(long, value_parser = one_of(MODEL_KINDS))]
    kind: String,

    /// The provider's id for the model.
    #[arg(long)]
    upstream: String,

    /// A ComfyUI workflow template, as JSON or @file.
    #[arg(long)]
    template: Option<JsonSource>,

    /// What it takes: `text`, `first_frame`, `reference`. Comma-separated.
    #[arg(long, value_delimiter = ',')]
    inputs: Option<Vec<String>>,

    /// Frame shapes it makes. Comma-separated.
    #[arg(long, value_delimiter = ',')]
    aspect_ratios: Option<Vec<String>>,

    /// Seconds it makes, for video. Comma-separated.
    #[arg(long, value_delimiter = ',')]
    durations: Option<Vec<u32>>,

    /// Voice ids, for speech. The first is the default.
    #[arg(long, value_delimiter = ',')]
    voices: Option<Vec<String>>,

    /// USD per unit. Default 0.
    #[arg(long)]
    price_usd: Option<f64>,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProvidersRemoveModelArgs {
    /// The model id, `custom/<slug>`.
    #[arg(long)]
    model: String,

    /// Whose model: your team's, or the instance's (a platform admin only).
    #[arg(long, value_parser = one_of(PROVIDER_SCOPES))]
    scope: Option<String>,
}

#[derive(Debug, Clone, Subcommand)]
pub enum BrandCmd {
    /// Re-derive the brand context from the website.
    Analyze(BrandAnalyzeArgs),

    /// Throw the derived brand context away, so the next analysis starts from nothing.
    Clear(BrandClearArgs),
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrandClearArgs {
    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

#[derive(Debug, Clone, Args)]
pub struct BrandAnalyzeArgs {
    #[command(flatten)]
    body: BrandAnalyzeBody,

    #[command(flatten)]
    wait: WaitArgs,
}

#[derive(Debug, Clone, Args, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrandAnalyzeBody {
    /// The site to read. Defaults to the workspace's own website.
    #[arg(long)]
    url: Option<String>,

    #[command(flatten)]
    #[serde(flatten)]
    workspace: WorkspaceArg,
}

// ─────────────────────────── the command table ───────────────────────────

/// One command: the words that reach it, the endpoint it calls, and how it waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    /// The subcommand path, exactly as clap names it.
    pub words: &'static [&'static str],
    /// The registry id of the endpoint this command calls.
    pub endpoint: &'static str,
    /// What `--wait` polls, when the command offers it.
    pub wait: Option<WaitKind>,
    /// Whether a 409 means "this call started the work" rather than "no".
    pub retry_on_conflict: bool,
    /// A second spelling of a command that already exists. Not counted for coverage.
    pub alias: bool,
}

impl Row {
    /// The command name used in help, in errors and in the idempotency key material.
    #[must_use]
    pub fn name(&self) -> String {
        self.words.join(" ")
    }

    /// The endpoint, resolved. `None` only if a row names an id the registry does not have,
    /// which `parity.rs` refuses to let happen.
    #[must_use]
    pub fn endpoint(&self) -> Option<&'static Endpoint> {
        Endpoint::by_id(self.endpoint)
    }
}

const fn row(words: &'static [&'static str], endpoint: &'static str) -> Row {
    Row {
        words,
        endpoint,
        wait: None,
        retry_on_conflict: false,
        alias: false,
    }
}

const fn waits(mut r: Row, kind: WaitKind) -> Row {
    r.wait = Some(kind);
    r
}

const fn conflict_is_progress(mut r: Row) -> Row {
    r.retry_on_conflict = true;
    r
}

const fn alias(mut r: Row) -> Row {
    r.alias = true;
    r
}

/// Every command, and the endpoint behind it.
///
/// `parity.rs` checks that every row is a real clap command, every command has a row, and every
/// published endpoint is reachable from exactly one non-alias row.
pub static COMMAND_ROWS: &[Row] = &[
    row(&["whoami"], "get-me"),
    alias(row(&["auth", "whoami"], "get-me")),
    row(&["usage"], "get-usage"),
    row(&["billing", "invoices"], "get-billing-invoices"),
    row(&["workspaces", "list"], "get-workspaces"),
    row(&["workspaces", "create"], "post-workspaces"),
    row(&["workspaces", "get"], "get-workspace"),
    row(&["workspaces", "update"], "patch-workspace"),
    row(&["workspaces", "archive"], "post-workspace-archive"),
    row(&["workspaces", "restore"], "post-workspace-restore"),
    row(&["workspaces", "default"], "post-workspace-default"),
    row(&["brand-kit", "get"], "get-workspace-brand-kit"),
    row(&["brand-kit", "update"], "patch-workspace-brand-kit"),
    row(&["brand-kit", "reset"], "delete-workspace-brand-kit"),
    row(&["accounts", "list"], "get-accounts"),
    row(&["accounts", "vicevox"], "get-vicevox"),
    row(&["accounts", "vicevox-key"], "post-vicevox-api-key"),
    waits(row(&["create"], "post-videos"), WaitKind::Video),
    waits(row(&["remix"], "post-remix"), WaitKind::Video),
    waits(row(&["edit"], "post-video-edit"), WaitKind::Video),
    waits(row(&["clip"], "post-clips"), WaitKind::Video),
    waits(row(&["bulk"], "post-videos-bulk"), WaitKind::Bulk),
    waits(row(&["bulk-status"], "get-videos-bulk"), WaitKind::Bulk),
    row(&["generate"], "post-generations"),
    alias(row(&["generations", "create"], "post-generations")),
    row(&["generations", "list"], "get-generations"),
    row(&["generations", "get"], "get-generation"),
    waits(
        row(&["generations", "accept"], "post-generation-accept"),
        WaitKind::Content,
    ),
    row(&["generations", "variants"], "post-generation-variants"),
    waits(row(&["posts", "create"], "post-posts"), WaitKind::Post),
    row(&["posts", "preview"], "post-posts-preview"),
    // No wait: `WaitKind::Post` polls one id, and an import has many.
    row(&["posts", "import"], "post-posts-import"),
    row(&["posts", "list"], "get-posts"),
    waits(row(&["posts", "get"], "get-post"), WaitKind::Post),
    row(&["posts", "cancel"], "delete-post"),
    row(&["posts", "approve"], "post-post-approve"),
    row(&["posts", "reject"], "post-post-reject"),
    row(&["posts", "reschedule"], "post-post-reschedule"),
    // No wait: a release can be `scheduled` for next week, and `WaitKind::Post` would block until
    // then. Use `posts get --wait`.
    row(&["posts", "publish"], "post-post-publish"),
    row(&["posts", "edit"], "patch-post"),
    row(&["calendar"], "get-calendar"),
    row(&["automations", "create"], "post-automations"),
    row(&["automations", "list"], "get-automations"),
    waits(
        row(&["automations", "get"], "get-automation"),
        WaitKind::Automation,
    ),
    row(&["automations", "update"], "patch-automation"),
    waits(
        row(&["automations", "generate"], "post-automation-generate"),
        WaitKind::Automation,
    ),
    waits(
        row(&["automations", "extend"], "post-automation-extend"),
        WaitKind::Automation,
    ),
    row(&["automations", "launch"], "post-automation-launch"),
    row(&["automations", "pause"], "post-automation-pause"),
    row(&["automations", "resume"], "post-automation-resume"),
    row(&["automations", "cancel"], "post-automation-cancel"),
    row(&["automations", "posts"], "get-automation-posts"),
    row(&["influencers", "list"], "get-influencers"),
    row(&["influencers", "create"], "post-influencers"),
    row(
        &["influencers", "consent-artefact"],
        "post-influencer-consent-artefact",
    ),
    row(&["influencers", "consent"], "post-influencer-consent"),
    row(&["influencers", "get"], "get-influencer"),
    row(&["influencers", "delete"], "delete-influencer"),
    row(&["influencers", "videos"], "get-influencer-videos"),
    waits(
        row(&["influencers", "render"], "post-influencer-videos"),
        WaitKind::Video,
    ),
    waits(row(&["videos", "get"], "get-video"), WaitKind::Video),
    row(&["assets", "list"], "get-assets"),
    row(&["assets", "create"], "post-assets"),
    row(&["assets", "upload"], "post-uploads"),
    row(&["assets", "complete"], "post-upload-complete"),
    row(&["assets", "update"], "patch-asset"),
    row(&["assets", "delete"], "delete-asset"),
    row(&["assets", "link"], "get-asset-share"),
    row(&["assets", "share"], "post-asset-share"),
    row(&["assets", "unshare"], "delete-asset-share"),
    waits(
        row(&["content", "status"], "get-content"),
        WaitKind::Content,
    ),
    conflict_is_progress(waits(
        row(&["content", "download"], "get-content-download"),
        WaitKind::Download,
    )),
    waits(
        row(
            &["content", "character-swap"],
            "post-content-character-swap",
        ),
        WaitKind::Content,
    ),
    waits(
        row(
            &["content", "green-screen-mobile"],
            "post-content-green-screen-mobile",
        ),
        WaitKind::Content,
    ),
    waits(
        row(&["content", "clone-video"], "post-content-clone-video"),
        WaitKind::Content,
    ),
    waits(
        row(&["content", "talking-head"], "post-content-talking-head"),
        WaitKind::Content,
    ),
    waits(
        row(
            &["content", "talking-head-green-screen"],
            "post-content-talking-head-green-screen",
        ),
        WaitKind::Content,
    ),
    waits(
        row(&["content", "interview"], "post-content-interview"),
        WaitKind::Content,
    ),
    waits(
        row(
            &["content", "product-spokesperson"],
            "post-content-product-spokesperson",
        ),
        WaitKind::Content,
    ),
    waits(
        row(&["content", "grid-video"], "post-content-grid-video"),
        WaitKind::Content,
    ),
    waits(
        row(&["content", "listicle"], "post-content-listicle"),
        WaitKind::Content,
    ),
    waits(
        row(
            &["content", "ask-me-anything"],
            "post-content-ask-me-anything",
        ),
        WaitKind::Content,
    ),
    waits(
        row(&["content", "ranking"], "post-content-ranking"),
        WaitKind::Content,
    ),
    waits(
        row(&["content", "split-screen"], "post-content-split-screen"),
        WaitKind::Content,
    ),
    waits(
        row(&["content", "fade-in-video"], "post-content-fade-in-video"),
        WaitKind::Content,
    ),
    waits(
        row(&["content", "hook-demo"], "post-content-hook-demo"),
        WaitKind::Content,
    ),
    row(&["trends"], "get-trends"),
    row(&["analytics", "overview"], "get-analytics-overview"),
    row(&["analytics", "posts"], "get-analytics-posts"),
    row(&["analytics", "export"], "get-analytics-export"),
    row(&["analytics", "share"], "post-analytics-reports"),
    row(&["analytics", "revoke"], "delete-analytics-report"),
    row(&["webhooks", "list"], "get-webhooks"),
    row(&["webhooks", "create"], "post-webhooks"),
    row(&["webhooks", "update"], "patch-webhook"),
    row(&["webhooks", "delete"], "delete-webhook"),
    row(&["providers", "list"], "get-providers"),
    row(&["providers", "add"], "post-providers"),
    row(&["providers", "update"], "patch-provider"),
    row(&["providers", "remove"], "delete-provider"),
    row(&["providers", "test"], "post-provider-test"),
    row(&["providers", "routes"], "get-provider-routes"),
    row(&["providers", "set-routes"], "post-provider-routes"),
    row(&["providers", "default"], "post-provider-defaults"),
    row(&["providers", "add-model"], "post-provider-models"),
    row(&["providers", "remove-model"], "delete-provider-model"),
    waits(
        row(&["brand", "analyze"], "post-brand-analyze"),
        WaitKind::Brand,
    ),
    row(&["brand", "clear"], "delete-brand"),
    row(&["models", "list"], "get-models"),
    row(&["models", "quote"], "post-models-quote"),
    waits(row(&["lab", "run"], "post-lab-runs"), WaitKind::LabRun),
    row(&["lab", "runs"], "get-lab-runs"),
    row(&["lab", "get"], "get-lab-run"),
    waits(row(&["lab", "plan"], "post-lab-chains"), WaitKind::LabChain),
    row(&["lab", "plan-get"], "get-lab-chain"),
    waits(
        row(&["lab", "finish"], "post-lab-item-finish"),
        WaitKind::LabRun,
    ),
    row(&["lab", "mark"], "patch-lab-item"),
    row(&["lab", "link"], "get-lab-item-share"),
    row(&["lab", "share"], "post-lab-item-share"),
    row(&["lab", "unshare"], "delete-lab-item-share"),
    row(&["lab", "advise"], "post-lab-advise"),
    row(&["lab", "compose"], "post-lab-compose"),
    row(&["lab", "brief"], "post-lab-brief"),
    row(&["apps", "list"], "get-apps"),
    row(&["apps", "effects"], "get-effects"),
    row(&["apps", "get"], "get-app"),
    waits(row(&["apps", "run"], "post-app-run"), WaitKind::LabChain),
    row(&["apps", "camera-moves"], "get-camera-moves"),
    row(&["looks", "list"], "get-looks"),
    row(&["looks", "create"], "post-looks"),
    row(&["looks", "delete"], "delete-look"),
    row(&["looks", "from-image"], "post-looks-from-image"),
    row(&["elements", "list"], "get-elements"),
    row(&["elements", "get"], "get-element"),
    row(&["elements", "create"], "post-elements"),
    row(&["elements", "edit"], "patch-element"),
    row(&["elements", "delete"], "delete-element"),
    row(&["elements", "versions"], "get-element-versions"),
    row(&["elements", "version"], "get-element-version"),
    row(&["elements", "add-image"], "post-element-images"),
    row(&["elements", "consent"], "post-element-consent"),
    row(&["elements", "resolve"], "post-elements-resolve"),
    row(&["elements", "builder"], "get-elements-builder"),
    row(&["elements", "starters"], "get-elements-starters"),
    row(&["elements", "copy-starter"], "post-elements-starter"),
    row(&["elements", "from-prompt"], "post-elements-from-prompt"),
    row(&["elements", "from-photos"], "post-elements-from-photos"),
    waits(
        row(&["elements", "from-product"], "post-elements-from-product"),
        WaitKind::Element,
    ),
    row(&["elements", "from-script"], "post-elements-from-script"),
    row(&["elements", "check"], "post-element-check"),
    waits(
        row(&["elements", "cast"], "post-elements-from-builder"),
        WaitKind::LabRun,
    ),
    waits(
        row(&["elements", "sheet"], "post-element-sheet"),
        WaitKind::LabRun,
    ),
    waits(
        row(&["elements", "voice-preview"], "post-element-voice-preview"),
        WaitKind::LabRun,
    ),
    row(&["productions", "templates"], "get-production-templates"),
    row(&["productions", "list"], "get-productions"),
    row(&["productions", "create"], "post-productions"),
    row(&["productions", "get"], "get-production"),
    row(&["productions", "update"], "patch-production"),
    row(&["productions", "delete"], "delete-production"),
    waits(
        row(&["productions", "run"], "post-production-stage-run"),
        WaitKind::Production,
    ),
    waits(
        row(&["productions", "approve"], "post-production-stage-approve"),
        WaitKind::Production,
    ),
    row(&["productions", "cancel"], "post-production-cancel"),
    waits(
        row(&["productions", "retake"], "post-production-takes"),
        WaitKind::Production,
    ),
    row(&["productions", "pick"], "post-production-take-pick"),
    row(&["productions", "timeline"], "get-production-timeline"),
    row(&["productions", "edit"], "patch-production-timeline"),
    row(&["productions", "export"], "get-production-export"),
    waits(
        row(&["productions", "publish"], "post-production-publish"),
        WaitKind::Production,
    ),
    row(&["series", "list"], "get-series-list"),
    row(&["series", "create"], "post-series"),
    row(&["series", "get"], "get-series"),
    row(&["series", "update"], "patch-series"),
];

/// Find the row for a resolved subcommand path.
#[must_use]
pub fn row_for(words: &[String]) -> Option<&'static Row> {
    COMMAND_ROWS.iter().find(|row| {
        row.words.len() == words.len() && row.words.iter().zip(words).all(|(a, b)| *a == b.as_str())
    })
}

// ─────────────────────────── turning arguments into a call ───────────────────────────

/// Everything the dispatcher needs to make one call.
#[derive(Debug, Clone)]
pub struct Plan {
    pub endpoint: &'static Endpoint,
    /// The command name, for the idempotency key and for messages.
    pub command: String,
    /// The path with its ids substituted and encoded.
    pub path: String,
    /// The query, as an object. Empty when there is none.
    pub query: Value,
    /// The body, when there is one to send.
    pub body: Option<Value>,
    pub wait: Option<WaitKind>,
    pub retry_on_conflict: bool,
    /// `--wait`, `--timeout`, `--poll-interval`, defaulted for commands that have none.
    pub wait_args: WaitArgs,
    /// `--idempotency-key`, when the command offers it and the caller used it.
    pub idempotency_override: Option<String>,
}

/// Assemble a [`Plan`] from a row and whatever the command parsed.
struct Builder {
    row: &'static Row,
    endpoint: &'static Endpoint,
    path: String,
    query: Value,
    body: Option<Value>,
    wait_args: WaitArgs,
    idempotency_override: Option<String>,
}

impl Builder {
    fn new(row: &'static Row) -> Result<Self, CliError> {
        let endpoint = row.endpoint().ok_or_else(|| {
            CliError::failure(format!(
                "internal: `{}` names the endpoint {}, which is not in the registry",
                row.name(),
                row.endpoint
            ))
        })?;
        Ok(Self {
            row,
            endpoint,
            path: endpoint.path.to_owned(),
            query: Value::Object(serde_json::Map::new()),
            body: None,
            wait_args: WaitArgs {
                wait: None,
                timeout: None,
                poll_interval: None,
            },
            idempotency_override: None,
        })
    }

    /// Substitute `{id}`, percent-encoded.
    fn path_id(mut self, path: &PathId) -> Result<Self, CliError> {
        let id = path.require(&self.row.name())?;
        self.path = self.endpoint.path.replace("{id}", &encode_path_segment(id));
        Ok(self)
    }

    /// Substitute a second path parameter, such as `{stage}`, percent-encoded.
    fn path_param(mut self, name: &str, value: &str) -> Self {
        self.path = self
            .path
            .replace(&format!("{{{name}}}"), &encode_path_segment(value));
        self
    }

    fn query<T: Serialize>(mut self, args: &T) -> Result<Self, CliError> {
        self.query = Value::Object(object_from(args)?);
        Ok(self)
    }

    fn body<T: Serialize>(mut self, args: &T) -> Result<Self, CliError> {
        let map = object_from(args)?;
        // An empty body is no body: `{}` would change the idempotency key and differ from the npm
        // CLI.
        self.body = if map.is_empty() {
            None
        } else {
            Some(Value::Object(map))
        };
        Ok(self)
    }

    fn wait(mut self, args: &WaitArgs) -> Self {
        self.wait_args = args.clone();
        self
    }

    fn idempotency(mut self, args: &IdempotencyArgs) -> Self {
        self.idempotency_override.clone_from(&args.idempotency_key);
        self
    }

    fn build(self) -> Plan {
        Plan {
            endpoint: self.endpoint,
            command: self.row.name(),
            path: self.path,
            query: self.query,
            body: self.body,
            wait: self.row.wait,
            retry_on_conflict: self.row.retry_on_conflict,
            wait_args: self.wait_args,
            idempotency_override: self.idempotency_override,
        }
    }
}

impl Command {
    /// Turn parsed arguments into the call they describe.
    ///
    /// `&mut self` because JSON-valued arguments read files or stdin here, not in the parser.
    pub fn plan(&mut self, row: &'static Row, io: &dyn InputSource) -> Result<Plan, CliError> {
        let b = Builder::new(row)?;
        let plan = match self {
            Self::Version => {
                return Err(CliError::failure(
                    "internal: `version` is answered without a call",
                ));
            }
            Self::Pricing => {
                return Err(CliError::failure(
                    "internal: `pricing` is answered from `crates/core` without a call",
                ));
            }
            // Grouped by argument shape rather than one arm per command.
            // A call with no parameters at all.
            Self::Whoami
            | Self::Auth(AuthCmd::Whoami)
            | Self::Workspaces(WorkspacesCmd::List)
            | Self::Accounts(AccountsCmd::Vicevox)
            | Self::Webhooks(WebhooksCmd::List)
            | Self::Usage
            | Self::Billing(BillingCmd::Invoices)
            | Self::Apps(AppsCmd::CameraMoves)
            | Self::Productions(ProductionsCmd::Templates) => b.build(),
            Self::Apps(AppsCmd::List(a) | AppsCmd::Effects(a)) => b.query(a)?.build(),
            Self::Apps(AppsCmd::Run(a)) => {
                a.body.inputs.resolve("inputs", io)?;
                b.path_id(&a.path)?
                    .body(&a.body)?
                    .wait(&a.wait)
                    .idempotency(&a.idempotency)
                    .build()
            }

            // `app.rs` answers `auth login` and `auth logout` before the table; reaching this
            // arm is a dispatcher bug.
            Self::Auth(AuthCmd::Login(_) | AuthCmd::Logout) => {
                return Err(CliError::failure(
                    "internal: `auth login` and `auth logout` are answered without a call",
                ));
            }

            // An id in the path, and nothing else.
            Self::Workspaces(
                WorkspacesCmd::Get(a)
                | WorkspacesCmd::Archive(a)
                | WorkspacesCmd::Restore(a)
                | WorkspacesCmd::SetDefault(a),
            )
            | Self::BrandKit(BrandKitCmd::Get(a) | BrandKitCmd::Reset(a))
            | Self::Generations(GenerationsCmd::Get(a))
            | Self::Posts(PostsCmd::Cancel(a) | PostsCmd::Publish(a))
            | Self::Automations(
                AutomationsCmd::Pause(a) | AutomationsCmd::Resume(a) | AutomationsCmd::Cancel(a),
            )
            | Self::Influencers(InfluencersCmd::Get(a) | InfluencersCmd::Delete(a))
            | Self::Assets(AssetsCmd::Delete(a) | AssetsCmd::Link(a) | AssetsCmd::Unshare(a))
            | Self::Webhooks(WebhooksCmd::Delete(a))
            | Self::Lab(
                LabCmd::Get(a) | LabCmd::PlanGet(a) | LabCmd::Link(a) | LabCmd::Unshare(a),
            )
            | Self::Looks(LooksCmd::Delete(a))
            | Self::Elements(
                ElementsCmd::Get(a) | ElementsCmd::Delete(a) | ElementsCmd::Versions(a),
            )
            | Self::Apps(AppsCmd::Get(a))
            | Self::Productions(
                ProductionsCmd::Get(a)
                | ProductionsCmd::Delete(a)
                | ProductionsCmd::Cancel(a)
                | ProductionsCmd::Timeline(a)
                | ProductionsCmd::Export(a),
            )
            | Self::Series(SeriesCmd::Get(a))
            | Self::Analytics(AnalyticsCmd::Revoke(a)) => b.path_id(&a.path)?.build(),

            Self::Models(ModelsCmd::List(a)) => b.query(a)?.build(),
            Self::Models(ModelsCmd::Quote(a)) => b.body(a)?.build(),
            Self::Lab(LabCmd::Run(a)) => {
                resolve_json(&mut a.body.voices, "voices", io)?;
                resolve_json(&mut a.body.turns, "turns", io)?;
                b.body(&a.body)?
                    .wait(&a.wait)
                    .idempotency(&a.idempotency)
                    .build()
            }
            Self::Lab(LabCmd::Runs(a)) => b.query(a)?.build(),
            Self::Lab(LabCmd::Plan(a)) => {
                a.body.steps.resolve("steps", io)?;
                resolve_json(&mut a.body.sources, "sources", io)?;
                b.body(&a.body)?
                    .wait(&a.wait)
                    .idempotency(&a.idempotency)
                    .build()
            }
            Self::Lab(LabCmd::Finish(a)) => b
                .path_id(&a.path)?
                .body(&a.body)?
                .wait(&a.wait)
                .idempotency(&a.idempotency)
                .build(),
            Self::Lab(LabCmd::Mark(a)) => b.path_id(&a.path)?.body(&a.body)?.build(),
            Self::Lab(LabCmd::Share(a)) | Self::Assets(AssetsCmd::Share(a)) => {
                b.path_id(&a.path)?.body(&a.body)?.build()
            }
            Self::Lab(LabCmd::Advise(a)) => b.body(a)?.build(),
            Self::Lab(LabCmd::Compose(a)) => {
                resolve_json(&mut a.cast, "cast", io)?;
                resolve_json(&mut a.director, "director", io)?;
                b.body(a)?.build()
            }
            Self::Lab(LabCmd::Brief(a)) => {
                resolve_json(&mut a.messages, "messages", io)?;
                b.body(&BriefBody {
                    messages: a.turns()?,
                    workspace: &a.workspace,
                })?
                .build()
            }
            Self::Looks(LooksCmd::List(a)) | Self::Series(SeriesCmd::List(a)) => {
                b.query(a)?.build()
            }
            Self::Looks(LooksCmd::Create(a)) => b.body(a)?.build(),
            Self::Looks(LooksCmd::FromImage(a)) => b.body(a)?.build(),
            Self::Elements(command) => command.plan(b, io)?,

            Self::Productions(ProductionsCmd::List(a)) => b.query(a)?.build(),
            Self::Productions(ProductionsCmd::Create(a)) => {
                resolve_json(&mut a.body.gates, "gates", io)?;
                b.body(&a.body)?.idempotency(&a.idempotency).build()
            }
            Self::Productions(ProductionsCmd::Update(a)) => {
                resolve_json(&mut a.body.gates, "gates", io)?;
                resolve_json(&mut a.body.script, "script", io)?;
                resolve_json(&mut a.body.storyboard, "storyboard", io)?;
                b.path_id(&a.path)?.body(&a.body)?.build()
            }
            Self::Productions(ProductionsCmd::Run(a)) => {
                let stage = a.stage.stage(&row.name())?;
                b.path_id(&a.stage.path)?
                    .path_param("stage", stage)
                    .body(&a.body)?
                    .wait(&a.stage.wait)
                    .idempotency(&a.stage.idempotency)
                    .build()
            }
            Self::Productions(ProductionsCmd::Approve(a)) => {
                let stage = a.stage(&row.name())?;
                b.path_id(&a.path)?
                    .path_param("stage", stage)
                    .wait(&a.wait)
                    .idempotency(&a.idempotency)
                    .build()
            }
            Self::Productions(ProductionsCmd::Retake(a)) => b
                .path_id(&a.path)?
                .body(&a.body)?
                .wait(&a.wait)
                .idempotency(&a.idempotency)
                .build(),
            Self::Productions(ProductionsCmd::Pick(a)) => {
                let take = a.take.as_deref().ok_or_else(|| {
                    CliError::usage("missing <take>")
                        .with_hint(format!("Usage: looptake {} <id> <take>", row.name()))
                })?;
                b.path_id(&a.path)?.path_param("take", take).build()
            }
            Self::Productions(ProductionsCmd::Edit(a)) => {
                a.body.timeline.resolve("timeline", io)?;
                b.path_id(&a.path)?.body(&a.body)?.build()
            }
            Self::Productions(ProductionsCmd::Publish(a)) => {
                b.path_id(&a.path)?.body(&a.body)?.wait(&a.wait).build()
            }
            Self::Series(SeriesCmd::Create(a)) => {
                a.bible.resolve("bible", io)?;
                b.body(a)?.build()
            }
            Self::Series(SeriesCmd::Update(a)) => {
                resolve_json(&mut a.body.bible, "bible", io)?;
                b.path_id(&a.path)?.body(&a.body)?.build()
            }

            // An id in the path, plus the flags that poll it to a terminal state.
            Self::Generations(GenerationsCmd::Accept(a))
            | Self::Posts(PostsCmd::Get(a))
            | Self::Automations(AutomationsCmd::Get(a) | AutomationsCmd::Generate(a))
            | Self::Videos(VideosCmd::Get(a))
            | Self::BulkStatus(a)
            | Self::Content(ContentCmd::Status(a) | ContentCmd::Download(a)) => {
                b.path_id(&a.path)?.wait(&a.wait).build()
            }

            Self::Workspaces(WorkspacesCmd::Create(a)) => b.body(a)?.build(),
            Self::Accounts(AccountsCmd::List(a)) => b.query(a)?.build(),
            Self::Accounts(AccountsCmd::VicevoxKey(a)) => b.body(a)?.build(),

            Self::Create(a) => b
                .body(&a.body)?
                .wait(&a.wait)
                .idempotency(&a.idempotency)
                .build(),
            Self::Remix(a) => b
                .body(&a.body)?
                .wait(&a.wait)
                .idempotency(&a.idempotency)
                .build(),
            Self::Edit(a) => b
                .path_id(&a.path)?
                .body(&a.body)?
                .wait(&a.wait)
                .idempotency(&a.idempotency)
                .build(),
            Self::Clip(a) => b
                .body(&a.body)?
                .wait(&a.wait)
                .idempotency(&a.idempotency)
                .build(),
            Self::Bulk(a) => {
                // `@file` and `@-` are read here; unread, the body cannot be encoded.
                if let Some(csv) = a.body.csv.as_mut() {
                    csv.resolve("csv", io)?;
                }
                resolve_json(&mut a.body.rows, "rows", io)?;
                b.body(&a.body)?
                    .wait(&a.wait)
                    .idempotency(&a.idempotency)
                    .build()
            }
            Self::Generate(a) | Self::Generations(GenerationsCmd::Create(a)) => {
                b.body(&a.body)?.build()
            }
            Self::Generations(GenerationsCmd::List(a)) => b.query(a)?.build(),
            Self::Generations(GenerationsCmd::Variants(a)) => {
                b.path_id(&a.path)?.body(&a.body)?.build()
            }

            Self::Posts(PostsCmd::Create(a)) => {
                a.prepare(io)?;
                b.body(&a.body)?
                    .wait(&a.wait)
                    .idempotency(&a.idempotency)
                    .build()
            }
            // No idempotency and no wait: nothing is created.
            Self::Posts(PostsCmd::Preview(a)) => {
                a.prepare(io)?;
                b.body(&a.body)?.build()
            }
            // Idempotency matters most here (a repeat would be a second hundred posts); no wait,
            // as there is no single status to poll.
            Self::Posts(PostsCmd::Import(a)) => {
                a.prepare(io)?;
                b.body(&a.body)?.idempotency(&a.idempotency).build()
            }
            Self::Posts(PostsCmd::List(a)) => b.query(a)?.build(),
            // Not idempotent, no wait: the API answers a repeat with a 409, and the response is
            // already final.
            Self::Posts(PostsCmd::Approve(a) | PostsCmd::Reject(a)) => {
                b.path_id(&a.path)?.body(&a.body)?.build()
            }
            // Not idempotent: a replay would hide the 409 for a post that started publishing.
            Self::Posts(PostsCmd::Reschedule(a)) => b.path_id(&a.path)?.body(&a.body)?.build(),
            // Not idempotent: a replay would hide the 409 for a post that started publishing.
            Self::Posts(PostsCmd::Edit(a)) => {
                // `--per-platform` may be `@file` or `-`.
                a.prepare(io)?;
                b.path_id(&a.path)?.body(&a.body)?.build()
            }
            Self::Calendar(a) => b.query(a)?.build(),

            Self::Automations(AutomationsCmd::Create(a)) => {
                a.prepare(io)?;
                b.body(&a.body)?.build()
            }
            Self::Automations(AutomationsCmd::List(a)) => b.query(a)?.build(),
            Self::Automations(AutomationsCmd::Update(a)) => {
                a.prepare(io)?;
                b.path_id(&a.path)?.body(&a.body)?.build()
            }
            Self::Automations(AutomationsCmd::Extend(a)) => {
                b.path_id(&a.path)?.body(&a.body)?.wait(&a.wait).build()
            }
            Self::Automations(AutomationsCmd::Launch(a)) => {
                b.path_id(&a.path)?.idempotency(&a.idempotency).build()
            }
            Self::Automations(AutomationsCmd::Posts(a)) => {
                b.path_id(&a.path)?.query(&a.query)?.build()
            }

            Self::Influencers(InfluencersCmd::List(a)) => b.query(a)?.build(),
            Self::Influencers(InfluencersCmd::Create(a)) => {
                a.prepare(io)?;
                b.body(&a.body)?.idempotency(&a.idempotency).build()
            }
            Self::Influencers(InfluencersCmd::ConsentArtefact(a)) => b.body(&a.body)?.build(),
            Self::Influencers(InfluencersCmd::Consent(a)) => {
                a.prepare(io)?;
                b.path_id(&a.path)?.body(&a.body)?.build()
            }
            Self::Influencers(InfluencersCmd::Videos(a)) => {
                b.path_id(&a.path)?.query(&a.query)?.build()
            }
            Self::Influencers(InfluencersCmd::Render(a)) => b
                .path_id(&a.path)?
                .body(&a.body)?
                .wait(&a.wait)
                .idempotency(&a.idempotency)
                .build(),

            Self::Assets(AssetsCmd::List(a)) => b.query(a)?.build(),
            Self::Assets(AssetsCmd::Create(a)) => b.body(a)?.build(),
            Self::Assets(AssetsCmd::Upload(a)) => b.body(a)?.build(),
            Self::Assets(AssetsCmd::Complete(a)) => b.path_id(&a.path)?.body(&a.body)?.build(),
            Self::Assets(AssetsCmd::Update(a)) => b.path_id(&a.path)?.body(&a.body)?.build(),
            Self::Workspaces(WorkspacesCmd::Update(a)) => {
                b.path_id(&a.path)?.body(&a.body)?.build()
            }
            Self::BrandKit(BrandKitCmd::Update(a)) => {
                if let Some(captions) = a.body.captions.as_mut() {
                    captions.resolve("captions", io)?;
                }
                if let Some(outro) = a.body.outro.as_mut() {
                    outro.resolve("outro", io)?;
                }
                b.path_id(&a.path)?.body(&a.body)?.build()
            }

            Self::Content(ContentCmd::CharacterSwap(a)) => a.studio(b)?,
            Self::Content(ContentCmd::GreenScreenMobile(a)) => a.studio(b)?,
            Self::Content(ContentCmd::CloneVideo(a)) => a.studio(b)?,
            Self::Content(ContentCmd::TalkingHead(a)) => a.studio(b)?,
            Self::Content(ContentCmd::TalkingHeadGreenScreen(a)) => a.studio(b)?,
            Self::Content(ContentCmd::Interview(a)) => a.studio(b)?,
            Self::Content(ContentCmd::ProductSpokesperson(a)) => a.studio(b)?,
            Self::Content(ContentCmd::GridVideo(a)) => a.studio(b)?,
            Self::Content(ContentCmd::Listicle(a)) => a.studio(b)?,
            Self::Content(ContentCmd::AskMeAnything(a) | ContentCmd::Ranking(a)) => a.studio(b)?,
            Self::Content(ContentCmd::SplitScreen(a)) => a.studio(b)?,
            Self::Content(ContentCmd::FadeInVideo(a)) => a.studio(b)?,
            Self::Content(ContentCmd::HookDemo(a)) => a.studio(b)?,

            Self::Trends(a) => b.query(a)?.build(),
            Self::Analytics(AnalyticsCmd::Overview(a)) => b.query(a)?.build(),
            Self::Analytics(AnalyticsCmd::Posts(a)) => b.query(a)?.build(),
            Self::Analytics(AnalyticsCmd::Export(a)) => b.query(a)?.build(),
            Self::Analytics(AnalyticsCmd::Share(a)) => b.body(a)?.build(),

            Self::Webhooks(WebhooksCmd::Create(a)) => b.body(a)?.build(),
            Self::Providers(ProvidersCmd::List(a)) => b.query(a)?.build(),
            Self::Providers(ProvidersCmd::Add(a)) => {
                resolve_json(&mut a.settings, "settings", io)?;
                b.body(a)?.build()
            }
            Self::Providers(ProvidersCmd::Update(a)) => {
                resolve_json(&mut a.body.settings, "settings", io)?;
                b.path_id(&a.path)?.query(&a.query)?.body(&a.body)?.build()
            }
            Self::Providers(ProvidersCmd::Remove(a) | ProvidersCmd::Test(a)) => {
                b.path_id(&a.path)?.query(&a.query)?.build()
            }
            Self::Providers(ProvidersCmd::Routes(a)) => b.query(a)?.build(),
            Self::Providers(ProvidersCmd::SetRoutes(a)) => {
                a.routes.resolve("routes", io)?;
                b.body(a)?.build()
            }
            Self::Providers(ProvidersCmd::Default(a)) => b.body(a)?.build(),
            Self::Providers(ProvidersCmd::AddModel(a)) => {
                resolve_json(&mut a.body.template, "template", io)?;
                b.path_id(&a.path)?.body(&a.body)?.build()
            }
            Self::Providers(ProvidersCmd::RemoveModel(a)) => b.query(a)?.build(),
            Self::Webhooks(WebhooksCmd::Update(a)) => b.path_id(&a.path)?.body(&a.body)?.build(),

            Self::Brand(BrandCmd::Analyze(a)) => b.body(&a.body)?.wait(&a.wait).build(),
            // A query, not a body: many proxies drop the body of a DELETE.
            Self::Brand(BrandCmd::Clear(a)) => b.query(a)?.build(),
        };
        Ok(plan)
    }
}

impl<T: Args + Serialize + Clone + std::fmt::Debug> StudioArgs<T> {
    fn studio(&self, builder: Builder) -> Result<Plan, CliError> {
        Ok(builder
            .body(&self.body)?
            .wait(&self.wait)
            .idempotency(&self.idempotency)
            .build())
    }
}

impl PostsCreateArgs {
    /// Resolve the JSON arguments and apply the rules the API would otherwise reject.
    ///
    /// Saves a round trip on the common first-post mistakes (`--deck` without `--format`, no
    /// accounts).
    fn prepare(&mut self, io: &dyn InputSource) -> Result<(), CliError> {
        if let Some(deck) = self.body.deck.as_mut() {
            deck.resolve("deck", io)?;
        }
        if let Some(selected) = self.body.selected_accounts.as_mut() {
            selected.resolve("selected-accounts", io)?;
        }
        resolve_json(&mut self.body.tiktok_options, "tiktok-options", io)?;
        resolve_json(&mut self.body.declarations, "declarations", io)?;
        resolve_json(&mut self.body.per_platform, "per-platform", io)?;
        self.accounts.merge_into(&mut self.body.selected_accounts);

        let has_source = self.body.suggestion_id.is_some()
            || self.body.content_id.is_some()
            || self.body.deck.is_some()
            || self.body.video_url.is_some()
            || self.body.images.is_some();
        if !has_source {
            return Err(CliError::usage("a post needs a content source").with_hint(
                "One of --suggestion-id, --content-id, --deck (with --format), --video-url or --images.",
            ));
        }
        if self.body.deck.is_some() && self.body.format.is_none() {
            return Err(CliError::usage("--deck needs --format")
                .with_hint("The format tells the renderer how to read the deck."));
        }
        if !self
            .body
            .selected_accounts
            .as_ref()
            .is_some_and(JsonSource::has_any_entry)
        {
            return Err(CliError::usage("no accounts selected").with_hint(
                "Pass --vicevox with account ids from `looptake accounts list`, or --selected-accounts with the JSON object.",
            ));
        }
        // A time without a schedule mode means `scheduled`; infer it to save a round trip.
        if self.body.scheduled_time.is_some() && self.body.schedule.is_none() {
            self.body.schedule = Some("scheduled".to_owned());
        }
        if self.body.schedule.as_deref() == Some("scheduled") && self.body.scheduled_time.is_none()
        {
            return Err(
                CliError::usage("--schedule scheduled needs --scheduled-time")
                    .with_hint("An ISO 8601 time in the future, for example 2026-09-01T15:00:00Z."),
            );
        }
        Ok(())
    }
}

impl PostsEditArgs {
    /// Resolve the one JSON argument this command takes.
    ///
    /// No emptiness rule: `--per-platform '{}'` and `--declarations '{}'` are real clears. The
    /// API still refuses an edit that names nothing.
    fn prepare(&mut self, io: &dyn InputSource) -> Result<(), CliError> {
        resolve_json(&mut self.body.per_platform, "per-platform", io)?;
        resolve_json(&mut self.body.declarations, "declarations", io)
    }
}

impl AutomationsCreateArgs {
    fn prepare(&mut self, io: &dyn InputSource) -> Result<(), CliError> {
        resolve_json(&mut self.body.cadence, "cadence", io)?;
        resolve_json(&mut self.body.settings, "settings", io)?;
        resolve_json(&mut self.body.tiktok_options, "tiktok-options", io)?;
        resolve_json(&mut self.body.declarations, "declarations", io)?;
        resolve_json(&mut self.body.selected_accounts, "selected-accounts", io)?;
        self.accounts.merge_into(&mut self.body.selected_accounts);
        Ok(())
    }
}

impl AutomationsUpdateArgs {
    fn prepare(&mut self, io: &dyn InputSource) -> Result<(), CliError> {
        resolve_json(&mut self.body.cadence, "cadence", io)?;
        resolve_json(&mut self.body.settings, "settings", io)?;
        resolve_json(&mut self.body.tiktok_options, "tiktok-options", io)?;
        resolve_json(&mut self.body.declarations, "declarations", io)?;
        resolve_json(&mut self.body.selected_accounts, "selected-accounts", io)?;
        self.accounts.merge_into(&mut self.body.selected_accounts);
        Ok(())
    }
}

impl InfluencersCreateArgs {
    /// Resolve `--consent`, and hold the caller to the rule that decides whether it belongs.
    ///
    /// Checked locally because the call uses the plan. A real person needs a release; a
    /// synthetic character must not have one.
    fn prepare(&mut self, io: &dyn InputSource) -> Result<(), CliError> {
        resolve_json(&mut self.body.consent, "consent", io)?;
        // The server's default (`SubjectKind::UNSTATED`): an unstated subject is a real person.
        // Never infer `synthetic`, which would skip the consent check.
        let stated = self.body.subject.as_deref();
        let real_person =
            stated.unwrap_or(SubjectKind::UNSTATED.as_str()) == SubjectKind::RealPerson.as_str();
        if real_person && self.body.consent.is_none() {
            return Err(CliError::usage(if stated.is_some() {
                "--subject real_person needs --consent"
            } else {
                "an unstated --subject means real_person, which needs --consent"
            })
            .with_hint(
                "Upload the release with `looptake influencers consent-artefact`, then pass --consent with { statement, artefact: { id, filename, kind } }. For a wholly invented character, say --subject synthetic instead.",
            ));
        }
        if !real_person && self.body.consent.is_some() {
            return Err(
                CliError::usage("--consent cannot be sent with a synthetic subject").with_hint(
                    "An invented character has nobody to hold a release from. Drop --consent, or say --subject real_person.",
                ),
            );
        }
        Ok(())
    }
}

impl InfluencersConsentArgs {
    /// Resolve `--artefact`, and refuse the one shape the API refuses.
    ///
    /// The document is required on attest and optional on withdraw and refuse, so stopping is
    /// never the harder path.
    fn prepare(&mut self, io: &dyn InputSource) -> Result<(), CliError> {
        resolve_json(&mut self.body.artefact, "artefact", io)?;
        if self.body.action == ConsentAction::Attest.as_str() && self.body.artefact.is_none() {
            return Err(CliError::usage("--action attest needs --artefact").with_hint(
                "Upload the release with `looptake influencers consent-artefact` and pass what it returned as { id, filename, kind }.",
            ));
        }
        Ok(())
    }
}

impl ElementsCmd {
    /// The call one `elements` subcommand makes.
    fn plan(&mut self, b: Builder, io: &dyn InputSource) -> Result<Plan, CliError> {
        Ok(match self {
            Self::List(a) => b.query(a)?.build(),
            Self::Get(a) | Self::Delete(a) | Self::Versions(a) => b.path_id(&a.path)?.build(),
            Self::Create(a) => {
                resolve_json(&mut a.images, "images", io)?;
                resolve_json(&mut a.voice, "voice", io)?;
                resolve_json(&mut a.consent, "consent", io)?;
                b.body(a)?.build()
            }
            Self::Edit(a) => {
                resolve_json(&mut a.body.images, "images", io)?;
                resolve_json(&mut a.body.voice, "voice", io)?;
                b.path_id(&a.path)?.body(&a.body)?.build()
            }
            Self::Version(a) => {
                let version = a.version.ok_or_else(|| {
                    CliError::usage("missing <version>")
                        .with_hint("Usage: looptake elements version <id> <version>")
                })?;
                let mut b = b.path_id(&a.path)?;
                b.path = b.path.replace("{version}", &version.to_string());
                b.build()
            }
            Self::AddImage(a) => b.path_id(&a.path)?.body(&a.body)?.build(),
            Self::Consent(a) => {
                resolve_json(&mut a.body.artefact, "artefact", io)?;
                b.path_id(&a.path)?.body(&a.body)?.build()
            }
            Self::Resolve(a) => {
                resolve_json(&mut a.pins, "pins", io)?;
                b.body(a)?.build()
            }
            Self::Builder | Self::Starters => b.build(),
            Self::CopyStarter(a) => b.path_id(&a.path)?.body(&a.body)?.build(),
            Self::FromPrompt(a) => b.body(a)?.build(),
            Self::FromPhotos(a) => {
                resolve_json(&mut a.consent, "consent", io)?;
                b.body(a)?.build()
            }
            Self::FromProduct(a) => b.body(&a.body)?.wait(&a.wait).build(),
            Self::FromScript(a) => {
                a.script.resolve("script", io)?;
                b.body(a)?.build()
            }
            Self::Check(a) => b.path_id(&a.path)?.body(&a.body)?.build(),
            Self::Cast(a) => {
                resolve_json(&mut a.body.brief, "brief", io)?;
                b.body(&a.body)?
                    .wait(&a.wait)
                    .idempotency(&a.idempotency)
                    .build()
            }
            Self::Sheet(a) => b
                .path_id(&a.path)?
                .body(&a.body)?
                .wait(&a.wait)
                .idempotency(&a.idempotency)
                .build(),
            Self::VoicePreview(a) => b
                .path_id(&a.path)?
                .body(&a.body)?
                .wait(&a.wait)
                .idempotency(&a.idempotency)
                .build(),
        })
    }
}

fn resolve_json(
    field: &mut Option<JsonSource>,
    flag: &'static str,
    io: &dyn InputSource,
) -> Result<(), CliError> {
    match field {
        Some(source) => source.resolve(flag, io),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::values::testing::FakeInput;
    use clap::CommandFactory as _;
    use serde_json::json;

    fn parse(argv: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(std::iter::once("looptake").chain(argv.iter().copied()))
    }

    fn planned(argv: &[&str]) -> Result<Plan, CliError> {
        plan_with(argv, &FakeInput::default())
    }

    fn plan_with(argv: &[&str], io: &dyn InputSource) -> Result<Plan, CliError> {
        let mut cli = parse(argv).map_err(|err| CliError::usage(err.to_string()))?;
        // Longest match first, as clap resolves it: `posts get post_1` is `posts get` plus a
        // positional.
        let leading: Vec<String> = argv
            .iter()
            .take_while(|token| !token.starts_with('-'))
            .map(|token| (*token).to_owned())
            .collect();
        let row = (1..=leading.len().min(2))
            .rev()
            .find_map(|length| row_for(&leading[..length]))
            .ok_or_else(|| CliError::failure("no row"))?;
        cli.command
            .as_mut()
            .ok_or_else(|| CliError::failure("no command"))?
            .plan(row, io)
    }

    #[test]
    fn the_command_tree_is_internally_consistent() {
        // clap's own assertions (duplicate flags, conflicting shorts, bad `conflicts_with`),
        // which would otherwise panic at first use.
        Cli::command().debug_assert();
    }

    #[test]
    fn a_multi_word_parameter_keeps_its_two_spellings_in_step() {
        // The flag is kebab-case and the wire field camelCase, both from one Rust identifier.
        let plan = planned(&[
            "posts",
            "create",
            "--suggestion-id",
            "gen_1",
            "--vicevox",
            "acc_1",
            "--scheduled-time",
            "2026-09-01T15:00:00Z",
        ])
        .expect("plans");
        let body = plan.body.expect("a body");
        assert_eq!(body["suggestionId"], json!("gen_1"));
        assert_eq!(body["scheduledTime"], json!("2026-09-01T15:00:00Z"));
        // …and the schedule mode is inferred rather than costing a round trip.
        assert_eq!(body["schedule"], json!("scheduled"));
        assert_eq!(body["selectedAccounts"], json!({"vicevox": ["acc_1"]}));
    }

    #[test]
    fn platform_flags_and_selected_accounts_compose() {
        let plan = planned(&[
            "posts",
            "create",
            "--content-id",
            "cnt_1",
            "--selected-accounts",
            r#"{"vicevox":["acc_9"]}"#,
            "--vicevox",
            "acc_1,acc_2",
        ])
        .expect("plans");
        let body = plan.body.expect("a body");
        assert_eq!(
            body["selectedAccounts"],
            json!({"vicevox": ["acc_9", "acc_1", "acc_2"]})
        );
    }

    #[test]
    fn a_post_with_no_content_source_is_refused_before_it_is_sent() {
        let err = planned(&["posts", "create", "--vicevox", "acc_1"]).expect_err("refused");
        assert_eq!(err.message, "a post needs a content source");
        assert_eq!(err.exit, crate::exit::Exit::Usage);

        let err = planned(&["posts", "create", "--content-id", "cnt_1"]).expect_err("refused");
        assert_eq!(err.message, "no accounts selected");

        let err = planned(&["posts", "create", "--deck", "{}", "--vicevox", "acc_1"])
            .expect_err("refused");
        assert_eq!(err.message, "--deck needs --format");

        let err = planned(&[
            "posts",
            "create",
            "--content-id",
            "cnt_1",
            "--vicevox",
            "acc_1",
            "--schedule",
            "scheduled",
        ])
        .expect_err("refused");
        assert_eq!(err.message, "--schedule scheduled needs --scheduled-time");
    }

    #[test]
    fn a_deck_can_come_from_a_file_or_from_stdin() {
        let plan = plan_with(
            &[
                "posts",
                "create",
                "--deck",
                "@deck.json",
                "--format",
                "walloftext",
                "--vicevox",
                "acc_1",
            ],
            &FakeInput::with_file("deck.json", r#"{"version":1}"#),
        )
        .expect("plans");
        assert_eq!(plan.body.expect("a body")["deck"], json!({"version": 1}));

        let plan = plan_with(
            &[
                "posts",
                "create",
                "--deck",
                "@-",
                "--format",
                "slideshow",
                "--vicevox",
                "acc_1",
            ],
            &FakeInput::with_stdin(r#"{"version":1}"#),
        )
        .expect("plans");
        assert_eq!(plan.body.expect("a body")["deck"], json!({"version": 1}));
    }

    #[test]
    fn a_lab_audio_run_sends_its_fields_under_their_wire_names() {
        let plan = planned(&[
            "lab",
            "run",
            "--kind",
            "music",
            "--prompt",
            "A rainy café",
            "--models",
            "google/lyria-3-clip-preview",
            "--bpm",
            "80",
            "--music-key",
            "A minor",
        ])
        .expect("plans");
        let body = plan.body.expect("a body");
        assert_eq!(
            body["key"],
            json!("A minor"),
            "--music-key is the music `key`"
        );
        assert_eq!(body.get("musicKey"), None);
        assert_eq!(body["bpm"], json!(80));

        // No prompt: a dub fills its own. Languages take commas or repetition.
        let plan = planned(&[
            "lab",
            "run",
            "--kind",
            "dub",
            "--models",
            "elevenlabs/eleven-v4",
            "--source-audio-url",
            "https://example.com/a.mp3",
            "--seconds",
            "30",
            "--languages",
            "de,es-ES",
            "--languages",
            "ja",
            "--clone-voice",
        ])
        .expect("plans");
        let body = plan.body.expect("a body");
        assert_eq!(body.get("prompt"), None);
        assert_eq!(body["languages"], json!(["de", "es-ES", "ja"]));
        assert_eq!(body["cloneVoice"], json!(true));

        let plan = plan_with(
            &[
                "lab",
                "run",
                "--kind",
                "speech",
                "--models",
                "elevenlabs/eleven-v4",
                "--turns",
                "@turns.json",
                "--voices",
                r#"{"elevenlabs/eleven-v4":"sarah"}"#,
            ],
            &FakeInput::with_file(
                "turns.json",
                r#"[{"speaker":"Ana","text":"Hi."},{"speaker":"Ben","text":"Hello."}]"#,
            ),
        )
        .expect("plans");
        let body = plan.body.expect("a body");
        assert_eq!(body["turns"][1]["speaker"], json!("Ben"));
        assert_eq!(body["voices"], json!({"elevenlabs/eleven-v4": "sarah"}));

        assert!(
            parse(&[
                "lab",
                "run",
                "--kind",
                "dub",
                "--models",
                "m",
                "--languages",
                "xx"
            ])
            .is_err()
        );
        assert!(
            parse(&[
                "lab", "run", "--kind", "music", "--models", "m", "--bpm", "300"
            ])
            .is_err()
        );
    }

    #[test]
    fn documented_defaults_are_shown_and_never_sent() {
        // Defaults are not sent: they would change the idempotency key and pin API behaviour.
        let plan = planned(&["generate"]).expect("plans");
        assert_eq!(plan.body, None, "an untouched generate sends no body");

        let plan = planned(&["posts", "list"]).expect("plans");
        assert_eq!(plan.query, json!({}), "no page, no limit, no status");
    }

    #[test]
    fn an_id_is_positional_or_a_flag_and_is_encoded_into_the_path() {
        let plan = planned(&["posts", "get", "post_9d21c7"]).expect("plans");
        assert_eq!(plan.path, "/posts/post_9d21c7");

        let plan = planned(&["posts", "get", "--id", "post_9d21c7"]).expect("plans");
        assert_eq!(plan.path, "/posts/post_9d21c7");

        let plan = planned(&["posts", "get", "../me"]).expect("plans");
        assert_eq!(plan.path, "/posts/..%2Fme", "an id cannot change the route");

        let err = planned(&["posts", "get"]).expect_err("needs an id");
        assert_eq!(err.message, "missing <id>");
        assert!(
            err.hint
                .unwrap_or_default()
                .contains("looptake posts get <id>")
        );
    }

    #[test]
    fn a_boolean_never_eats_the_next_token() {
        // `--json posts list` must not read "posts" as the value of --json, as in the npm CLI.
        let cli = parse(&["--json", "posts", "list"]).expect("parses");
        assert_eq!(cli.global.json, Some(true));

        let cli = parse(&["posts", "list", "--json=false"]).expect("parses");
        assert_eq!(cli.global.json, Some(false));
    }

    #[test]
    fn closed_sets_are_enforced_locally_rather_than_by_a_round_trip() {
        assert!(parse(&["generate", "--format", "nope"]).is_err());
        assert!(parse(&["generate", "--format", "walloftext"]).is_ok());
        assert!(parse(&["generate", "--count", "11"]).is_err());
        assert!(parse(&["posts", "list", "--status", "posted"]).is_ok());
        assert!(parse(&["posts", "list", "--status", "rendering"]).is_err());
        assert!(parse(&["trends", "--kind", "sound"]).is_ok());
        assert!(parse(&["usage"]).is_ok());
        assert!(
            parse(&[
                "webhooks",
                "create",
                "--url",
                "https://x",
                "--events",
                "nope"
            ])
            .is_err()
        );
    }

    #[test]
    fn required_parameters_are_enforced_before_a_request_is_spent() {
        assert!(parse(&["workspaces", "create"]).is_err());
        assert!(parse(&["workspaces", "create", "--name", "Northwind"]).is_ok());
        assert!(parse(&["calendar", "--from", "2026-09-01"]).is_err());
        assert!(parse(&["influencers", "create", "--name", "Mara"]).is_err());
        // `--subject` is optional to the parser, as the registry publishes it. Omitting it means
        // `real_person`, which needs `--consent`; `InfluencersCreateArgs::prepare` refuses that
        // before a request is spent.
        let unstated = [
            "influencers",
            "create",
            "--name",
            "Nova",
            "--image-url",
            "https://cdn.example.com/nova.jpg",
        ];
        assert!(
            parse(&unstated).is_ok(),
            "the parser must not be stricter than the contract"
        );
        let refused = planned(&unstated).expect_err("an unstated subject with no consent");
        assert!(
            refused.to_string().contains("real_person"),
            "the refusal has to name the default it applied: {refused}"
        );
        assert!(
            parse(&[
                "content",
                "hook-demo",
                "--hook-video-url",
                "https://a",
                "--demo-video-url",
                "https://b",
            ])
            .is_ok()
        );
    }

    #[test]
    fn aliases_from_the_npm_cli_still_work() {
        let plan = planned(&["posts", "list", "--ws", "ws_1"]).expect("plans");
        assert_eq!(plan.query["workspaceId"], json!("ws_1"));

        let plan = planned(&[
            "posts",
            "create",
            "--suggestion",
            "gen_1",
            "--vicevox",
            "acc_1",
            "--at",
            "2026-09-01T15:00:00Z",
        ])
        .expect("plans");
        let body = plan.body.expect("a body");
        assert_eq!(body["suggestionId"], json!("gen_1"));
        assert_eq!(body["scheduledTime"], json!("2026-09-01T15:00:00Z"));
    }

    #[test]
    fn a_studio_render_carries_its_wait_and_idempotency_flags() {
        let plan = planned(&[
            "content",
            "character-swap",
            "--video-url",
            "https://v",
            "--character",
            "https://c",
            "--wait",
            "--idempotency-key",
            "mine",
        ])
        .expect("plans");
        assert_eq!(plan.endpoint.id, "post-content-character-swap");
        assert_eq!(plan.wait, Some(WaitKind::Content));
        assert!(plan.wait_args.wanted());
        assert_eq!(plan.idempotency_override.as_deref(), Some("mine"));
        let body = plan.body.expect("a body");
        assert_eq!(body["characterImageUrl"], json!("https://c"));
        assert_eq!(body["videoUrl"], json!("https://v"));
    }

    #[test]
    fn generate_and_generations_create_are_the_same_call() {
        let direct = planned(&["generate", "--count", "3"]).expect("plans");
        let aliased = planned(&["generations", "create", "--count", "3"]).expect("plans");
        assert_eq!(direct.endpoint.id, aliased.endpoint.id);
        assert_eq!(direct.body, aliased.body);
    }

    #[test]
    fn a_decision_carries_its_note_and_nothing_else() {
        let plan = planned(&[
            "posts",
            "approve",
            "post_1",
            "--reason",
            "Checked line two.",
        ])
        .expect("plans");
        assert_eq!(plan.endpoint.id, "post-post-approve");
        assert_eq!(plan.path, "/posts/post_1/approve");
        assert_eq!(
            plan.body.expect("a body")["reason"],
            json!("Checked line two.")
        );
        // No `--wait`: the response is final. No `--idempotency-key`: a repeated decision is a
        // 409 that a replay would hide.
        assert!(plan.wait.is_none());

        let bare = planned(&["posts", "reject", "post_1"]).expect("plans");
        assert_eq!(bare.endpoint.id, "post-post-reject");
        assert_eq!(bare.path, "/posts/post_1/reject");
    }

    #[test]
    fn an_artefact_upload_declares_a_size_the_bucket_will_hold_to() {
        let plan = planned(&[
            "influencers",
            "consent-artefact",
            "--kind",
            "written_release",
            "--filename",
            "release.pdf",
            "--bytes",
            "184320",
        ])
        .expect("plans");
        assert_eq!(plan.endpoint.id, "post-influencer-consent-artefact");
        let body = plan.body.expect("a body");
        assert_eq!(body["kind"], json!("written_release"));
        assert_eq!(body["bytes"], json!(184_320));

        // The 32 MiB cap is the parser's, so an oversized file is refused before the upload URL
        // is minted.
        assert!(
            parse(&[
                "influencers",
                "consent-artefact",
                "--kind",
                "written_release",
                "--filename",
                "release.pdf",
                "--bytes",
                "33554433",
            ])
            .is_err()
        );
    }

    #[test]
    fn only_an_attestation_requires_a_document() {
        let io = FakeInput::with_file(
            "artefact.json",
            r#"{"id":"art_1","filename":"release.pdf","kind":"written_release"}"#,
        );
        let plan = plan_with(
            &[
                "influencers",
                "consent",
                "inf_1",
                "--action",
                "attest",
                "--statement",
                "Release on file.",
                "--artefact",
                "@artefact.json",
            ],
            &io,
        )
        .expect("plans");
        assert_eq!(plan.endpoint.id, "post-influencer-consent");
        assert_eq!(plan.path, "/influencers/inf_1/consent");
        let body = plan.body.expect("a body");
        assert_eq!(body["artefact"]["id"], json!("art_1"));

        // Withdrawing needs a statement and no document: stopping must stay the easier path.
        planned(&[
            "influencers",
            "consent",
            "inf_1",
            "--action",
            "withdraw",
            "--statement",
            "Withdrawn by email on 12 August.",
        ])
        .expect("plans");

        // ...and it may carry one, such as a revocation letter, which the API stores.
        let with_letter = plan_with(
            &[
                "influencers",
                "consent",
                "inf_1",
                "--action",
                "withdraw",
                "--statement",
                "Withdrawn by email.",
                "--artefact",
                "@artefact.json",
            ],
            &io,
        )
        .expect("a withdrawal may lodge the letter that caused it");
        assert_eq!(
            with_letter.body.expect("a body")["artefact"]["id"],
            json!("art_1")
        );
        // …and an attestation with nothing lodged is refused before the call.
        assert!(
            planned(&[
                "influencers",
                "consent",
                "inf_1",
                "--action",
                "attest",
                "--statement",
                "Release on file.",
            ])
            .is_err()
        );
    }

    #[test]
    fn a_real_person_needs_a_release_and_a_synthetic_character_cannot_have_one() {
        let io = FakeInput::with_file(
            "consent.json",
            r#"{"statement":"Signed release.","artefact":{"id":"art_1","filename":"release.pdf","kind":"written_release"}}"#,
        );
        let plan = plan_with(
            &[
                "influencers",
                "create",
                "--name",
                "Mara",
                "--image-url",
                "https://cdn.example.com/mara.jpg",
                "--subject",
                "real_person",
                "--consent",
                "@consent.json",
            ],
            &io,
        )
        .expect("plans");
        let body = plan.body.expect("a body");
        assert_eq!(body["subject"], json!("real_person"));
        assert_eq!(body["consent"]["artefact"]["id"], json!("art_1"));

        // Both halves of the rule are checked locally, saving a paid round trip.
        assert!(
            planned(&[
                "influencers",
                "create",
                "--name",
                "Mara",
                "--image-url",
                "https://cdn.example.com/mara.jpg",
                "--subject",
                "real_person",
            ])
            .is_err()
        );
        assert!(
            plan_with(
                &[
                    "influencers",
                    "create",
                    "--name",
                    "Nova",
                    "--image-url",
                    "https://cdn.example.com/nova.jpg",
                    "--subject",
                    "synthetic",
                    "--consent",
                    "@consent.json",
                ],
                &io,
            )
            .is_err()
        );
    }

    #[test]
    fn a_row_exists_for_every_command_and_every_endpoint() {
        // The coverage direction that needs no clap introspection; `parity.rs` does the rest.
        let mut covered: Vec<&str> = COMMAND_ROWS
            .iter()
            .filter(|row| !row.alias)
            .map(|row| row.endpoint)
            .collect();
        covered.sort_unstable();
        let before = covered.len();
        covered.dedup();
        assert_eq!(before, covered.len(), "two commands claim one endpoint");
        assert_eq!(covered.len(), crate::spec::ENDPOINTS.len());
        for row in COMMAND_ROWS {
            assert!(row.endpoint().is_some(), "{} names no endpoint", row.name());
        }
    }
}
