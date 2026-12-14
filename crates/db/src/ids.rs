//! Version 7 UUIDs, minted from the injected clock and entropy.
//!
//! v7 puts a millisecond timestamp first, so primary key indexes grow append-mostly, and the
//! application can mint the id before the INSERT (storage keys need it first). Clock and entropy are
//! parameters, so [`generate`] is deterministic under a [`FixedClock`] and [`SeededEntropy`].
//!
//! [`FixedClock`]: looptake_core::FixedClock
//! [`SeededEntropy`]: looptake_core::SeededEntropy

use looptake_core::{
    AccountId, ApiKeyId, AssetId, AutomationId, Clock, ContentId, ElementId, Entropy, GenerationId,
    InfluencerId, JobId, PostId, TeamId, TrendId, UserId, VideoId, WorkspaceId,
};
use uuid::Uuid;

/// Build a version 7 UUID: 48 bits of Unix milliseconds, then 74 bits of entropy.
///
/// Version and variant bits are stamped here, not trusted from the entropy source. A clock before
/// the epoch clamps to zero, so ids never sort after everything.
#[must_use]
pub fn uuid_v7(clock: &dyn Clock, entropy: &dyn Entropy) -> Uuid {
    let millis = u64::try_from(clock.now().timestamp_millis()).unwrap_or(0);

    let mut bytes = [0_u8; 16];
    // Big-endian, high 48 bits of the millisecond counter. Big-endian because UUID text order is
    // byte order: writing the timestamp any other way keeps the sortability in the binary form and
    // loses it in every log line, dashboard and `order by id::text` a human will ever write.
    let ts = millis.to_be_bytes();
    bytes[0..6].copy_from_slice(&ts[2..8]);

    entropy.fill(&mut bytes[6..16]);
    bytes[6] = (bytes[6] & 0x0f) | 0x70;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;

    Uuid::from_bytes(bytes)
}

/// The id newtypes in `looptake_core::ids`, behind one trait, so this crate has one generator and one
/// row accessor. Not a public conversion path between id types.
pub trait TypedId: Copy + Sized {
    /// Wrap a raw UUID.
    fn from_uuid(id: Uuid) -> Self;
    /// Unwrap to the raw UUID, for binding as a query parameter.
    fn as_uuid(self) -> Uuid;
}

macro_rules! typed_ids {
    ($($name:ident),+ $(,)?) => {
        $(
            impl TypedId for $name {
                fn from_uuid(id: Uuid) -> Self {
                    Self::from_uuid(id)
                }

                fn as_uuid(self) -> Uuid {
                    Self::as_uuid(self)
                }
            }
        )+
    };
}

typed_ids!(
    TeamId,
    WorkspaceId,
    UserId,
    GenerationId,
    ContentId,
    PostId,
    AutomationId,
    InfluencerId,
    VideoId,
    AssetId,
    AccountId,
    ApiKeyId,
    TrendId,
    JobId,
    ElementId,
);

/// Mint a new typed id. The turbofish (`generate::<PostId>(clock, entropy)`) names the id kind at the
/// call site.
pub fn generate<I: TypedId>(clock: &dyn Clock, entropy: &dyn Entropy) -> I {
    I::from_uuid(uuid_v7(clock, entropy))
}

#[cfg(test)]
mod tests {
    use super::*;
    use looptake_core::{FixedClock, SeededEntropy};
    use std::str::FromStr;

    fn fixed(rfc3339: &str) -> FixedClock {
        FixedClock::parse(rfc3339).expect("test timestamp parses")
    }

    #[test]
    fn ids_minted_later_sort_after_ids_minted_earlier() {
        // The entire reason this module exists. If this fails, every primary key index in the
        // schema is being written in random order and the fix is not a smaller page size.
        let clock = fixed("2026-08-12T10:00:00Z");
        let entropy = SeededEntropy::for_tests(7);

        let first: PostId = generate(&clock, &entropy);
        clock.advance(chrono::TimeDelta::milliseconds(1));
        let second: PostId = generate(&clock, &entropy);
        clock.advance(chrono::TimeDelta::seconds(30));
        let third: PostId = generate(&clock, &entropy);

        assert!(first < second, "{first} should sort before {second}");
        assert!(second < third, "{second} should sort before {third}");

        // And the text form sorts the same way, which is what makes `order by id` in psql useful.
        assert!(first.to_string() < second.to_string());
        assert!(second.to_string() < third.to_string());
    }

    #[test]
    fn two_ids_in_the_same_millisecond_still_differ() {
        // Sortability must not cost uniqueness. A batch of ten generations is created inside one
        // millisecond routinely, and the only thing separating those ids is the entropy tail.
        let clock = fixed("2026-08-12T10:00:00Z");
        let entropy = SeededEntropy::for_tests(11);

        let ids: Vec<GenerationId> = (0..64).map(|_| generate(&clock, &entropy)).collect();
        let mut unique = ids.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(
            unique.len(),
            ids.len(),
            "ids collided within one millisecond"
        );
    }

    #[test]
    fn the_version_and_variant_bits_say_v7() {
        // Postgres will store any 16 bytes. The libraries on the other side of the API — and the
        // people reading `select id from posts` — read the version nibble to know whether the
        // prefix means anything.
        let clock = fixed("2026-08-12T10:00:00Z");
        let entropy = SeededEntropy::for_tests(3);
        let id = uuid_v7(&clock, &entropy);

        assert_eq!(id.get_version_num(), 7, "{id} is not a v7 UUID");
        assert_eq!(id.get_variant(), uuid::Variant::RFC4122);
    }

    #[test]
    fn the_timestamp_prefix_is_the_clock_not_the_wall() {
        // Injected time has to actually reach the bytes; a v7 built from `SystemTime::now()` would
        // pass every other test in this file.
        let clock = fixed("2026-08-12T10:00:00Z");
        let entropy = SeededEntropy::for_tests(5);
        let id = uuid_v7(&clock, &entropy);

        let expected = u64::try_from(clock.now().timestamp_millis()).expect("after the epoch");
        let mut prefix = [0_u8; 8];
        prefix[2..8].copy_from_slice(&id.as_bytes()[0..6]);
        assert_eq!(u64::from_be_bytes(prefix), expected);
    }

    #[test]
    fn a_pre_epoch_clock_clamps_instead_of_wrapping() {
        // A negative `timestamp_millis` cast to `u64` is a value close to `u64::MAX`, whose top
        // 48 bits are all ones — an id that sorts after every id this product will ever mint.
        // Clamping keeps the ordering total even when the clock is nonsense.
        let clock = fixed("1969-01-01T00:00:00Z");
        let entropy = SeededEntropy::for_tests(2);
        let id = uuid_v7(&clock, &entropy);

        assert_eq!(&id.as_bytes()[0..6], &[0, 0, 0, 0, 0, 0]);
        assert_eq!(id.get_version_num(), 7);
    }

    #[test]
    fn a_generated_id_round_trips_through_its_wire_form() {
        // Ids cross the API as strings and come back as query parameters. A generator that
        // produced something `FromStr` rejects would only fail on the second request.
        let clock = fixed("2026-08-12T10:00:00Z");
        let entropy = SeededEntropy::for_tests(13);
        let id: WorkspaceId = generate(&clock, &entropy);

        let parsed = WorkspaceId::from_str(&id.to_string()).expect("round trip");
        assert_eq!(parsed, id);
    }

    #[test]
    fn the_typed_id_trait_does_not_launder_one_id_type_into_another() {
        // `TypedId` exists so this crate can write one generator, not so a `PostId` can become a
        // `ContentId`. The round trip below is the only conversion it offers, and it is the
        // identity — anything else would have to go through `Uuid` explicitly and visibly.
        let clock = fixed("2026-08-12T10:00:00Z");
        let entropy = SeededEntropy::for_tests(17);
        let post: PostId = generate(&clock, &entropy);

        assert_eq!(PostId::from_uuid(TypedId::as_uuid(post)), post);
    }
}
