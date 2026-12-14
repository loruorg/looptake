//! Turning columns into domain types.
//!
//! A decode failure is [`crate::DbError::Decode`], rendered as `internal_error` with the column name:
//! we wrote the row, so a migration or deploy is wrong. Never fall back to a default. Parsing lives
//! in [`parse_column`] and [`decode_json`], testable without a database.

use std::fmt::Display;
use std::str::FromStr;

use looptake_core::{Scope, ScopeSet};
use serde::de::DeserializeOwned;
use sqlx::postgres::PgRow;
use sqlx::{Postgres, Row as _};

use crate::error::{DbError, Result};
use crate::ids::TypedId;

/// Parse a column's text into a domain type, blaming the schema rather than the caller.
pub(crate) fn parse_column<T>(column: &'static str, raw: &str) -> Result<T>
where
    T: FromStr,
    T::Err: Display,
{
    raw.parse().map_err(|err| DbError::decode(column, err))
}

/// Deserialise a `jsonb` column into a domain type.
pub(crate) fn decode_json<T: DeserializeOwned>(
    column: &'static str,
    value: serde_json::Value,
) -> Result<T> {
    serde_json::from_value(value).map_err(|err| DbError::decode(column, err))
}

/// Parse a `text[]` of scope strings. Fails on the first unknown entry rather than dropping it.
pub(crate) fn parse_scopes(column: &'static str, raw: &[String]) -> Result<ScopeSet> {
    let mut scopes = Vec::with_capacity(raw.len());
    for entry in raw {
        scopes.push(parse_column::<Scope>(column, entry)?);
    }
    Ok(ScopeSet::new(scopes))
}

/// Column accessors that map failures to [`DbError::Decode`] with the column's name attached.
///
/// `sqlx`'s own error says "error occurred while decoding column 3", which is true and unusable in
/// a log line: nobody knows which column three is six months later.
pub(crate) trait RowExt {
    /// A column, decoded by `sqlx` and re-blamed on the schema.
    fn col<'r, T>(&'r self, column: &'static str) -> Result<T>
    where
        T: sqlx::Decode<'r, Postgres> + sqlx::Type<Postgres>;

    /// A `uuid` column as a typed id.
    fn id<I: TypedId>(&self, column: &'static str) -> Result<I>;

    /// A nullable `uuid` column as a typed id.
    fn opt_id<I: TypedId>(&self, column: &'static str) -> Result<Option<I>>;

    /// A `text` column parsed into a domain enum.
    fn wire<T>(&self, column: &'static str) -> Result<T>
    where
        T: FromStr,
        T::Err: Display;

    /// A nullable `text` column parsed into a domain enum.
    fn opt_wire<T>(&self, column: &'static str) -> Result<Option<T>>
    where
        T: FromStr,
        T::Err: Display;

    /// A `jsonb` column deserialised into a domain type.
    fn json<T: DeserializeOwned>(&self, column: &'static str) -> Result<T>;

    /// A nullable `jsonb` column as a domain type. SQL NULL and JSON `null` both become `None`.
    fn opt_json<T: DeserializeOwned>(&self, column: &'static str) -> Result<Option<T>>;

    /// A `text[]` column of API key scopes.
    fn scopes(&self, column: &'static str) -> Result<ScopeSet>;
}

impl RowExt for PgRow {
    fn col<'r, T>(&'r self, column: &'static str) -> Result<T>
    where
        T: sqlx::Decode<'r, Postgres> + sqlx::Type<Postgres>,
    {
        self.try_get(column)
            .map_err(|err| DbError::decode(column, err))
    }

    fn id<I: TypedId>(&self, column: &'static str) -> Result<I> {
        Ok(I::from_uuid(self.col::<uuid::Uuid>(column)?))
    }

    fn opt_id<I: TypedId>(&self, column: &'static str) -> Result<Option<I>> {
        Ok(self.col::<Option<uuid::Uuid>>(column)?.map(I::from_uuid))
    }

    fn wire<T>(&self, column: &'static str) -> Result<T>
    where
        T: FromStr,
        T::Err: Display,
    {
        let raw: String = self.col(column)?;
        parse_column(column, &raw)
    }

    fn opt_wire<T>(&self, column: &'static str) -> Result<Option<T>>
    where
        T: FromStr,
        T::Err: Display,
    {
        match self.col::<Option<String>>(column)? {
            Some(raw) => parse_column(column, &raw).map(Some),
            None => Ok(None),
        }
    }

    fn json<T: DeserializeOwned>(&self, column: &'static str) -> Result<T> {
        decode_json(column, self.col::<serde_json::Value>(column)?)
    }

    fn opt_json<T: DeserializeOwned>(&self, column: &'static str) -> Result<Option<T>> {
        match self.col::<Option<serde_json::Value>>(column)? {
            None | Some(serde_json::Value::Null) => Ok(None),
            Some(value) => decode_json(column, value).map(Some),
        }
    }

    fn scopes(&self, column: &'static str) -> Result<ScopeSet> {
        let raw: Vec<String> = self.col(column)?;
        parse_scopes(column, &raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use looptake_core::{Deck, PostStatus, Ratio};

    #[test]
    fn a_column_that_no_longer_parses_is_our_bug_and_names_itself() {
        // A deploy that renamed a status leaves rows the code cannot read. The customer who
        // happened to open that post did nothing wrong, so this is a 500 — and it has to say which
        // column, because "invalid input syntax" six months later is unactionable.
        let err = parse_column::<PostStatus>("status", "publishing_v2").expect_err("must fail");
        assert_eq!(
            err.api_error_type(),
            looptake_core::ApiErrorType::InternalError
        );
        assert!(err.to_string().contains("status"), "{err}");
        assert!(err.to_string().contains("publishing_v2"), "{err}");
    }

    #[test]
    fn a_good_column_parses_into_the_domain_type() {
        assert_eq!(
            parse_column::<PostStatus>("status", "posted").expect("parses"),
            PostStatus::Posted
        );
        assert_eq!(
            parse_column::<Ratio>("ratio", "9:16").expect("parses"),
            Ratio::R9x16
        );
    }

    #[test]
    fn a_deck_round_trips_through_the_json_column() {
        // The deck is the render blueprint and it lives in a `jsonb` column. If this stops
        // round-tripping, every stored deck becomes unrenderable at once.
        let deck = Deck::new(Ratio::R9x16, 8_000, 30);
        let value = serde_json::to_value(&deck).expect("serialise");
        let back: Deck = decode_json("deck", value).expect("deserialise");
        assert_eq!(back, deck);
        assert_eq!(back.content_hash(), deck.content_hash());
    }

    #[test]
    fn a_malformed_deck_blames_the_column_it_came_from() {
        let err = decode_json::<Deck>("deck", serde_json::json!({"version": "one"}))
            .expect_err("must fail");
        assert!(err.to_string().contains("deck"), "{err}");
        assert_eq!(
            err.api_error_type(),
            looptake_core::ApiErrorType::InternalError
        );
    }

    #[test]
    fn scopes_are_sorted_and_deduplicated_on_the_way_out_of_the_column() {
        // The column is a `text[]` in whatever order it was written. `GET /me` renders it, and two
        // API nodes must render the same key identically or a customer diffing two responses sees
        // a change that is not there.
        let raw = [
            "posts:write".to_owned(),
            "accounts:read".to_owned(),
            "posts:write".to_owned(),
        ];
        let scopes = parse_scopes("scopes", &raw).expect("parse");
        assert_eq!(scopes.to_wire(), "accounts:read posts:write");
    }

    #[test]
    fn one_unknown_scope_fails_the_whole_key_rather_than_being_dropped() {
        // A key that quietly loses a scope authenticates fine and 403s on the one route the
        // integration needed. Failing loudly points at the deploy that removed the scope.
        let raw = ["posts:write".to_owned(), "posts:teleport".to_owned()];
        let err = parse_scopes("scopes", &raw).expect_err("must fail");
        assert!(err.to_string().contains("posts:teleport"), "{err}");
    }
}
