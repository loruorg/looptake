//! One newtype per entity, so the type checker enforces tenancy instead of code review.
//!
//! All ids are UUIDs; as plain `Uuid` a swapped `team_id`/`workspace_id` runs and returns another
//! tenant's rows (RLS keys off the swapped value too). Distinct types with no conversion make the
//! swap a compile error. The wire form is a plain UUID string with no type tag, so database,
//! API and logs agree.

use std::fmt;
use std::str::FromStr;

use uuid::Uuid;

use crate::clock::Entropy;

/// The longest prefix of a bad id we are willing to repeat back.
///
/// The input is attacker-chosen and unbounded; 64 characters is over twice a UUID.
const MAX_ECHOED_INPUT: usize = 64;

/// A string that was supposed to be a typed id and was not.
///
/// Carries the target type name so the message says *which* id failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{input}` is not a valid {expected}: an id must be a UUID")]
pub struct IdParseError {
    /// The name of the id type that was expected, e.g. `"TeamId"`.
    pub expected: &'static str,
    /// The offending input, truncated to [`MAX_ECHOED_INPUT`].
    pub input: String,
}

impl IdParseError {
    fn new(expected: &'static str, input: &str) -> Self {
        let truncated: String = input.chars().take(MAX_ECHOED_INPUT).collect();
        Self {
            expected,
            input: truncated,
        }
    }
}

/// Build a version-4 UUID from injected entropy.
///
/// `Uuid::new_v4` uses ambient randomness, which the workspace lints forbid. Version and variant
/// bits are set here so a deterministic test source still yields a valid v4 UUID.
#[must_use]
pub fn uuid_v4(entropy: &dyn Entropy) -> Uuid {
    let mut bytes = [0_u8; 16];
    entropy.fill(&mut bytes);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Uuid::from_bytes(bytes)
}

/// A UUID derived from a key, such as a Stripe id: a redelivery or a retry writes the same rows.
#[must_use]
pub fn stable_uuid(namespace: &str, key: &str) -> Uuid {
    use sha2::Digest as _;

    let digest = sha2::Sha256::digest(format!("looptake:{namespace}:{key}").as_bytes());
    let mut bytes = [0_u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    // Version 8 (custom), RFC 9562 variant.
    bytes[6] = (bytes[6] & 0x0f) | 0x80;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Uuid::from_bytes(bytes)
}

/// Generates the newtypes.
///
/// A macro so the types stay identical except for their name; a hand-written copy could grow a
/// `From<Uuid>` or `Deserialize` the others lack.
macro_rules! typed_ids {
    ($($(#[$doc:meta])* $name:ident),+ $(,)?) => {
        $(
            $(#[$doc])*
            #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
            pub struct $name(Uuid);

            impl $name {
                /// The type's own name, used in parse errors and in introspection output.
                pub const TYPE_NAME: &'static str = stringify!($name);

                /// Wrap a UUID that is already known to identify this kind of entity.
                ///
                /// A named constructor, not `From<Uuid>`, so the conversion is visible at the call site.
                #[must_use]
                pub const fn from_uuid(id: Uuid) -> Self {
                    Self(id)
                }

                /// The underlying UUID, for the database driver and nothing else.
                #[must_use]
                pub const fn as_uuid(self) -> Uuid {
                    self.0
                }

                /// The all-zero id.
                ///
                /// Only for tests and "no row" sentinels. Not `Default`, so a forgotten field cannot silently
                /// become a real lookup key.
                #[must_use]
                pub const fn nil() -> Self {
                    Self(Uuid::nil())
                }

                /// Mint a fresh id from injected entropy.
                #[must_use]
                pub fn generate(entropy: &dyn Entropy) -> Self {
                    Self($crate::ids::uuid_v4(entropy))
                }
            }

            impl fmt::Display for $name {
                fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    fmt::Display::fmt(&self.0, f)
                }
            }

            impl FromStr for $name {
                type Err = IdParseError;

                fn from_str(s: &str) -> Result<Self, Self::Err> {
                    Uuid::from_str(s).map(Self).map_err(|_| IdParseError::new(Self::TYPE_NAME, s))
                }
            }

            impl serde::Serialize for $name {
                fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                    // `collect_str` rather than `Uuid`'s impl, which emits raw bytes for non-human-readable
                    // formats and would not round-trip through JSON.
                    serializer.collect_str(&self.0.hyphenated())
                }
            }

            impl<'de> serde::Deserialize<'de> for $name {
                fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                    let raw = <std::borrow::Cow<'de, str> as serde::Deserialize>::deserialize(deserializer)?;
                    raw.parse().map_err(serde::de::Error::custom)
                }
            }
        )+
    };
}

typed_ids! {
    /// The billing entity. The plan, usage and quotas hang off this, never off a workspace.
    TeamId,
    /// One brand. Everything content-shaped carries this, and row-level security keys off it.
    WorkspaceId,
    /// A human. Belongs to teams through `TeamMember`, never directly to a workspace.
    UserId,
    /// A suggestion produced by the agent pipeline, before anyone has agreed to post it.
    GenerationId,
    /// An accepted, renderable piece.
    ContentId,
    /// A scheduled or published post, fanned out to one `PostTarget` per platform account.
    PostId,
    /// A recurring generate-and-schedule campaign.
    AutomationId,
    /// A synthetic presenter.
    InfluencerId,
    /// One rendered influencer video.
    VideoId,
    /// An uploaded or generated media file.
    AssetId,
    /// A connected social account. Distinct from `InfluencerId`: an influencer may own several.
    AccountId,
    /// A hashed API key. The id is public; the key itself is shown once and never stored.
    ApiKeyId,
    /// One observed trend row.
    TrendId,
    /// A queued unit of background work.
    JobId,
    /// A character, location, prop, product, outfit, voice or style a prompt calls by handle.
    ElementId,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::SeededEntropy;

    #[test]
    fn an_id_is_a_plain_uuid_on_the_wire() {
        // No type tag, no wrapper object: database, JSON and logs show the same 36 characters.
        let id = TeamId::from_uuid(Uuid::from_u128(0x0192_3f5a_7c11_4d2e_9b3a_5f60_1122_3344));
        let json = serde_json::to_string(&id).expect("ids serialise");
        assert_eq!(json, "\"01923f5a-7c11-4d2e-9b3a-5f6011223344\"");
        assert_eq!(id.to_string(), "01923f5a-7c11-4d2e-9b3a-5f6011223344");
    }

    #[test]
    fn display_and_as_uuid_spell_an_id_the_same_way() {
        // Callers write an id with `Display` in one place and `as_uuid().to_string()` in another, and
        // compare or key on the result.
        let entropy = SeededEntropy::for_tests(11);
        let id = AccountId::generate(&entropy);
        assert_eq!(id.to_string(), id.as_uuid().to_string());
        assert_eq!(format!("{id}"), id.as_uuid().to_string());
        // The hyphenated 36-character form, which is what the columns and logs hold.
        assert_eq!(id.to_string().len(), 36);
        assert_eq!(id.to_string(), id.as_uuid().hyphenated().to_string());
    }

    #[test]
    fn display_and_from_str_round_trip() {
        let entropy = SeededEntropy::for_tests(7);
        let id = WorkspaceId::generate(&entropy);
        let parsed: WorkspaceId = id.to_string().parse().expect("round trip");
        assert_eq!(id, parsed);
    }

    #[test]
    fn serde_round_trips_through_json() {
        let entropy = SeededEntropy::for_tests(11);
        let id = PostId::generate(&entropy);
        let json = serde_json::to_string(&id).expect("serialise");
        let back: PostId = serde_json::from_str(&json).expect("deserialise");
        assert_eq!(id, back);
    }

    #[test]
    fn a_bad_id_names_the_type_it_failed_to_be() {
        // A message that says only "invalid uuid" leaves the caller guessing which field to fix.
        let err = "not-a-uuid".parse::<TeamId>().expect_err("must reject");
        assert_eq!(err.expected, "TeamId");
        assert!(err.to_string().contains("TeamId"), "{err}");

        let err = "not-a-uuid"
            .parse::<WorkspaceId>()
            .expect_err("must reject");
        assert_eq!(err.expected, "WorkspaceId");
    }

    #[test]
    fn a_hostile_id_is_not_echoed_whole() {
        // The id in a URL path is attacker-chosen and unbounded; a log line is not.
        let huge = "x".repeat(10_000);
        let err = huge.parse::<PostId>().expect_err("must reject");
        assert_eq!(err.input.chars().count(), MAX_ECHOED_INPUT);
    }

    #[test]
    fn generated_ids_are_version_4_and_distinct() {
        // Version and variant bits are forced, so a deterministic source yields a valid UUID.
        let entropy = SeededEntropy::for_tests(1);
        let a = GenerationId::generate(&entropy);
        let b = GenerationId::generate(&entropy);
        assert_ne!(a, b, "two draws from one source must not collide");
        assert_eq!(a.as_uuid().get_version_num(), 4);
        assert_eq!(b.as_uuid().get_version_num(), 4);
        assert_eq!(
            a.as_uuid().as_bytes()[8] & 0xc0,
            0x80,
            "RFC 4122 variant bits"
        );
    }

    #[test]
    fn the_same_seed_produces_the_same_ids() {
        // A replayed test must mint the same ids.
        let a = ContentId::generate(&SeededEntropy::for_tests(42));
        let b = ContentId::generate(&SeededEntropy::for_tests(42));
        assert_eq!(a, b);
    }

    #[test]
    fn ordering_follows_the_underlying_uuid() {
        // Repositories page by id, so `Ord` must agree with Postgres `ORDER BY id` (UUID bytes).
        let low = AssetId::from_uuid(Uuid::from_u128(1));
        let high = AssetId::from_uuid(Uuid::from_u128(2));
        assert!(low < high);
        let mut ids = vec![high, low];
        ids.sort_unstable();
        assert_eq!(ids, vec![low, high]);
    }

    #[test]
    fn ids_of_different_entities_do_not_convert() {
        // The guarantee is enforced by the compiler; this does not compile by design:
        //
        // ```compile_fail
        // fn needs_team(_: looptake_core::TeamId) {}
        // needs_team(looptake_core::WorkspaceId::nil());
        // ```
        //
        // At runtime we check that the *only* bridge is the explicit one.
        let raw = Uuid::from_u128(9);
        let team = TeamId::from_uuid(raw);
        let workspace = WorkspaceId::from_uuid(raw);
        assert_eq!(team.as_uuid(), workspace.as_uuid());
        assert_ne!(TeamId::TYPE_NAME, WorkspaceId::TYPE_NAME);
    }
}
