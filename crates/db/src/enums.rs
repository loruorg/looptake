//! Storage vocabularies with no business rule another crate needs (owner type, asset kind, job
//! status, ...). Domain enums live in `looptake_core`. Each is checked against its migration's CHECK
//! constraint by a test at the bottom of this file.

use std::fmt;
use std::str::FromStr;

/// A string that is not one of its column's values. Names the vocabulary, so the failing column is clear.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{value}` is not a valid {vocabulary}")]
pub struct UnknownValue {
    /// The enum the string was parsed for, e.g. `"OwnerType"`.
    pub vocabulary: &'static str,
    /// The offending value, truncated. These arrive in request bodies as well as from columns.
    pub value: String,
}

impl UnknownValue {
    fn new(vocabulary: &'static str, value: &str) -> Self {
        Self {
            vocabulary,
            value: value.chars().take(64).collect(),
        }
    }
}

/// Generates a closed vocabulary with one wire string per variant, so `Deserialize` and `FromStr`
/// always accept the same set.
macro_rules! wire_enum {
    (
        $(#[$enum_doc:meta])*
        $name:ident {
            $($(#[$variant_doc:meta])* $variant:ident => $wire:literal),+ $(,)?
        }
    ) => {
        $(#[$enum_doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum $name {
            $($(#[$variant_doc])* $variant),+
        }

        impl $name {
            /// Every value, in the order the CHECK constraint lists them.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            /// The wire string, which is also the stored value.
            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $wire),+
                }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl FromStr for $name {
            type Err = UnknownValue;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                match s {
                    $($wire => Ok(Self::$variant),)+
                    other => Err(UnknownValue::new(stringify!($name), other)),
                }
            }
        }

        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.serialize_str(self.as_str())
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                String::deserialize(d)?.parse().map_err(serde::de::Error::custom)
            }
        }
    };
}

wire_enum! {
    /// Whether a post, account or automation belongs to the brand or to one of its influencers. No
    /// `Default`: a silent `Brand` would publish an influencer post under the wrong identity.
    OwnerType {
        /// The workspace's own brand identity.
        Brand => "brand",
        /// A synthetic presenter. `influencer_id` must be set alongside.
        Influencer => "influencer",
    }
}

impl OwnerType {
    /// Whether this owner requires an `influencer_id` beside it. Checked by every writer, since the
    /// column is nullable.
    ///
    /// A rule about writes, not rows: deleting an influencer sets `influencer_id` null (`on delete set
    /// null` in 0012-0015) and keeps `owner_type = influencer`, which is the true history.
    #[must_use]
    pub const fn requires_influencer(self) -> bool {
        matches!(self, Self::Influencer)
    }
}

wire_enum! {
    /// Whether a post goes out as soon as it renders, or at a named instant (`0014_posts.sql`). Separate
    /// from a nullable `scheduled_time`, which is also null for drafts.
    ScheduleKind {
        /// Publish as soon as the render is ready.
        Asap => "asap",
        /// Publish at `scheduled_time`, which the schema then requires to be present.
        Scheduled => "scheduled",
    }
}

impl ScheduleKind {
    /// Whether this kind requires an instant. `0014` enforces the same rule as a CHECK.
    #[must_use]
    pub const fn requires_time(self) -> bool {
        matches!(self, Self::Scheduled)
    }
}

wire_enum! {
    /// Where a queued job is (`0019_job_queue.sql`). Only `dead` is a terminal failure.
    JobStatus {
        /// Waiting for a worker, or waiting for `run_at`.
        Pending => "pending",
        /// Leased by a worker.
        Running => "running",
        /// Finished.
        Succeeded => "succeeded",
        /// Out of attempts. A human has to look at it.
        Dead => "dead",
    }
}

impl JobStatus {
    /// Whether the job will not run again without somebody acting.
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Succeeded | Self::Dead)
    }

    /// Whether the job still occupies its dedupe key. Must match the `0019` partial unique index
    /// (`pending`, `running`).
    #[must_use]
    pub const fn holds_dedupe_key(self) -> bool {
        matches!(self, Self::Pending | Self::Running)
    }
}

wire_enum! {
    /// What kind of file an asset is. `0011_assets.sql`.
    AssetKind {
        /// A still.
        Image => "image",
        /// A clip.
        Video => "video",
        /// A track or a voice-over.
        Audio => "audio",
        /// A typeface the renderer may use.
        Font => "font",
    }
}

wire_enum! {
    /// Where an asset came from. `0107_asset_uploads.sql`.
    AssetSource {
        /// Sent through `POST /uploads`.
        Upload => "upload",
        /// An output of a Lab item, copied in when the item succeeded.
        Lab => "lab",
        /// Added by URL.
        Import => "import",
    }
}

// `TrendKind` is `looptake_core::TrendKind`: a domain entity that `crates/agent` ranks and the API
// returns. Its CHECK-constraint test still lives here with the others.

wire_enum! {
    /// How often a subscription bills. `0016_billing.sql`.
    BillingInterval {
        /// Charged every month.
        Monthly => "monthly",
        /// Charged once a year, at the price stored on the plan.
        Annual => "annual",
    }
}

wire_enum! {
    /// Where a subscription is with the payment provider. `0016_billing.sql`.
    SubscriptionStatus {
        /// Inside the free trial.
        Trialing => "trialing",
        /// Paid and current.
        Active => "active",
        /// A charge failed and the grace period is running.
        PastDue => "past_due",
        /// Ended.
        Canceled => "canceled",
        /// Checkout started and never finished.
        Incomplete => "incomplete",
    }
}

impl SubscriptionStatus {
    /// Whether this subscription still entitles the team to its plan. `past_due` counts (dunning may
    /// recover it), matching the partial unique index in `0016`.
    #[must_use]
    pub const fn is_live(self) -> bool {
        matches!(self, Self::Trialing | Self::Active | Self::PastDue)
    }
}

wire_enum! {
    /// Where an invoice is. `0016_billing.sql`.
    InvoiceStatus {
        /// Not yet issued.
        Draft => "draft",
        /// Issued and unpaid.
        Open => "open",
        /// Settled.
        Paid => "paid",
        /// Cancelled before payment.
        Void => "void",
        /// Written off.
        Uncollectible => "uncollectible",
    }
}

wire_enum! {
    /// Where one webhook delivery attempt is. `0020_webhooks.sql`.
    DeliveryStatus {
        /// Queued or waiting on a backoff.
        Pending => "pending",
        /// The endpoint answered 2xx.
        Delivered => "delivered",
        /// Out of attempts.
        Failed => "failed",
    }
}

wire_enum! {
    /// Who performed an audited action (`0023_audit_log.sql`): a user, a key, or the system.
    ActorType {
        /// A signed-in human.
        User => "user",
        /// An API key acting on its own.
        ApiKey => "api_key",
        /// The worker, a sweep, a webhook consumer.
        System => "system",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The quoted values of the first `check (<column> in (...))` for `column` in `sql`.
    fn check_list(sql: &str, column: &str) -> Vec<String> {
        let needle = format!("{column} in (");
        let start = sql
            .find(&needle)
            .unwrap_or_else(|| panic!("no `{needle}` in migration"));
        let rest = &sql[start + needle.len()..];
        let end = rest.find(')').expect("unterminated check list");
        rest[..end]
            .split(',')
            .map(|piece| piece.trim().trim_matches('\'').to_owned())
            .filter(|piece| !piece.is_empty())
            .collect()
    }

    fn wire<T: 'static>(all: &[T], as_str: impl Fn(&T) -> &'static str) -> Vec<String> {
        all.iter().map(|value| as_str(value).to_owned()).collect()
    }

    #[test]
    fn owner_type_matches_every_column_that_stores_one() {
        // Three tables carry this vocabulary. If they ever disagree, an influencer-owned
        // automation produces posts the posts table refuses, at generation time rather than at
        // review time — which is after the customer has already approved a batch.
        let expected = wire(OwnerType::ALL, |v| v.as_str());
        for (sql, name) in [
            (
                include_str!("../migrations/0009_social_accounts.sql"),
                "social_accounts",
            ),
            (include_str!("../migrations/0014_posts.sql"), "posts"),
            (
                include_str!("../migrations/0015_automations.sql"),
                "automations",
            ),
        ] {
            assert_eq!(check_list(sql, "owner_type"), expected, "{name}.owner_type");
        }
    }

    #[test]
    fn schedule_kind_matches_the_posts_constraint_and_its_check() {
        // Both halves. The vocabulary has to match the CHECK, and `requires_time` has to match the
        // *other* CHECK — the one that refuses a scheduled post with no instant. If they part, the
        // repository writes a row Postgres refuses at the last moment of a publish flow.
        let sql = include_str!("../migrations/0014_posts.sql");
        assert_eq!(
            check_list(sql, "schedule_kind"),
            wire(ScheduleKind::ALL, |v| v.as_str())
        );
        assert!(sql.contains("schedule_kind <> 'scheduled' or scheduled_time is not null"));
        assert!(ScheduleKind::Scheduled.requires_time());
        assert!(!ScheduleKind::Asap.requires_time());
    }

    #[test]
    fn job_status_matches_the_queue_constraint() {
        let sql = include_str!("../migrations/0019_job_queue.sql");
        assert_eq!(
            check_list(sql, "status"),
            wire(JobStatus::ALL, |v| v.as_str())
        );
    }

    #[test]
    fn the_dedupe_predicate_and_the_rust_reading_of_it_agree() {
        // Must match the partial unique index, or enqueue would expect a free key and hit a constraint error.
        let sql = include_str!("../migrations/0019_job_queue.sql");
        assert!(
            sql.contains("status in ('pending', 'running')"),
            "the index predicate changed"
        );
        for status in JobStatus::ALL {
            assert_eq!(
                status.holds_dedupe_key(),
                matches!(status, JobStatus::Pending | JobStatus::Running),
                "{status}"
            );
        }
    }

    #[test]
    fn asset_kind_matches_the_assets_constraint() {
        let sql = include_str!("../migrations/0011_assets.sql");
        assert_eq!(
            check_list(sql, "kind"),
            wire(AssetKind::ALL, |v| v.as_str())
        );
    }

    #[test]
    fn asset_source_matches_the_assets_constraint() {
        let sql = include_str!("../migrations/0107_asset_uploads.sql");
        assert_eq!(
            check_list(sql, "source"),
            wire(AssetSource::ALL, |v| v.as_str())
        );
    }

    #[test]
    fn trend_kind_matches_the_trends_constraint() {
        // The enum is `looptake_core`'s, but the constraint is this crate's, so the agreement is
        // checked here — a fifth kind added to the domain model and not to `0022` is an INSERT
        // Postgres refuses on the next daily refresh.
        let sql = include_str!("../migrations/0022_trends.sql");
        assert_eq!(
            check_list(sql, "kind"),
            wire(&looptake_core::TrendKind::ALL, |v| v.as_str())
        );
    }

    #[test]
    fn the_billing_vocabularies_match_their_constraints() {
        let sql = include_str!("../migrations/0016_billing.sql");
        assert_eq!(
            check_list(sql, "billing_interval"),
            wire(BillingInterval::ALL, |v| v.as_str())
        );
        assert_eq!(
            check_list(sql, "status"),
            wire(SubscriptionStatus::ALL, |v| v.as_str())
        );
        // The invoice constraint is the second `status in (...)` in the file, so it is found by
        // name rather than by position.
        let invoices = sql
            .split("create table invoices")
            .nth(1)
            .expect("invoices table");
        assert_eq!(
            check_list(invoices, "status"),
            wire(InvoiceStatus::ALL, |v| v.as_str())
        );
    }

    #[test]
    fn the_live_subscription_states_are_the_ones_the_unique_index_uses() {
        // `0016` allows one live subscription per team, and defines "live" in a partial index.
        // `is_live` is that same definition in Rust; if they part, a churned-and-returned customer
        // either cannot resubscribe or ends up with two live rows.
        let sql = include_str!("../migrations/0016_billing.sql");
        assert!(sql.contains("where status in ('trialing', 'active', 'past_due')"));
        for status in SubscriptionStatus::ALL {
            assert_eq!(
                status.is_live(),
                matches!(
                    status,
                    SubscriptionStatus::Trialing
                        | SubscriptionStatus::Active
                        | SubscriptionStatus::PastDue
                ),
                "{status}"
            );
        }
    }

    #[test]
    fn delivery_and_actor_vocabularies_match_their_constraints() {
        let webhooks = include_str!("../migrations/0020_webhooks.sql");
        let deliveries = webhooks
            .split("create table webhook_deliveries")
            .nth(1)
            .expect("deliveries table");
        assert_eq!(
            check_list(deliveries, "status"),
            wire(DeliveryStatus::ALL, |v| v.as_str())
        );

        let audit = include_str!("../migrations/0023_audit_log.sql");
        assert_eq!(
            check_list(audit, "actor_type"),
            wire(ActorType::ALL, |v| v.as_str())
        );
    }

    #[test]
    fn every_vocabulary_round_trips_and_rejects_what_it_does_not_know() {
        fn check<T>(all: &'static [T])
        where
            T: Copy + PartialEq + fmt::Debug + fmt::Display + FromStr<Err = UnknownValue>,
            T: serde::Serialize,
        {
            for value in all {
                let wire = value.to_string();
                assert_eq!(&T::from_str(&wire).expect("parse"), value);
                assert_eq!(
                    serde_json::to_string(value).expect("encode"),
                    format!("\"{wire}\"")
                );
            }
            assert!(T::from_str("definitely-not-a-value").is_err());
        }

        check(OwnerType::ALL);
        check(ScheduleKind::ALL);
        check(JobStatus::ALL);
        check(AssetKind::ALL);
        check(AssetSource::ALL);
        check(BillingInterval::ALL);
        check(SubscriptionStatus::ALL);
        check(InvoiceStatus::ALL);
        check(DeliveryStatus::ALL);
        check(ActorType::ALL);
    }

    #[test]
    fn a_hostile_value_is_not_echoed_whole() {
        // These are parsed from request bodies as well as from columns, so the input is
        // attacker-chosen and unbounded while a log line is not.
        let huge = "x".repeat(5_000);
        let err = huge.parse::<OwnerType>().expect_err("must reject");
        assert_eq!(err.value.chars().count(), 64);
        assert_eq!(err.vocabulary, "OwnerType");
    }

    #[test]
    fn an_influencer_owner_is_the_only_one_that_needs_an_influencer_id() {
        // The column is nullable because brand rows leave it null, so the pairing cannot be a
        // database constraint. Getting it wrong publishes under the wrong identity.
        assert!(OwnerType::Influencer.requires_influencer());
        assert!(!OwnerType::Brand.requires_influencer());
    }
}
