//! The test that keeps the Rust and npm CLIs from drifting apart.
//!
//! Reads `packages/cli/src/api-spec.gen.mjs` (generated from `apps/web/src/data/api-spec.ts`,
//! the registry behind `/openapi/v1.json`) at test time and checks every endpoint, command,
//! flag, requiredness and closed set here against it. Reads the npm file, not a copy, and
//! fails rather than skips when it cannot find it.

use std::collections::{BTreeMap, BTreeSet};

use clap::CommandFactory as _;
use serde::Deserialize;

use crate::commands::{COMMAND_ROWS, Cli};
use crate::spec::{ENDPOINTS, Method};

/// One endpoint, as the published registry describes it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RegistryEndpoint {
    id: String,
    method: String,
    path: String,
    scope: String,
    status: u16,
    rate_limit: String,
    #[serde(default)]
    usage: Option<RegistryUsage>,
    #[serde(default)]
    idempotent: bool,
    #[serde(default)]
    paginated: bool,
    /// Absent means `application/json`, which is every endpoint but the CSV export.
    #[serde(default)]
    produces: Option<String>,
    #[serde(default)]
    path_params: Vec<RegistryField>,
    #[serde(default)]
    query: Vec<RegistryField>,
    #[serde(default)]
    body: Vec<RegistryField>,
}

#[derive(Debug, Deserialize)]
struct RegistryUsage {
    per: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RegistryField {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    required: bool,
    #[serde(default)]
    values: Option<Vec<String>>,
}

/// Read `export const ENDPOINTS = [ … ];` out of the generated ESM module.
///
/// A slice, not a parse: the array is plain JSON (`JSON.stringify`), so no JavaScript runtime.
fn registry_source() -> String {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../packages/cli/src/api-spec.gen.mjs"
    );
    std::fs::read_to_string(path)
        .unwrap_or_else(|err| panic!("the npm CLI's registry must be readable at {path}: {err}"))
}

/// Read `export const NAME = [ … ];` out of the generated ESM module.
///
/// A slice, not a parse: every array is plain JSON (`JSON.stringify`), so no JavaScript runtime.
fn extract_array<T: serde::de::DeserializeOwned>(source: &str, name: &str) -> Option<Vec<T>> {
    let marker = format!("export const {name} = ");
    let start = source.find(&marker)? + marker.len();
    let tail = &source[start..];
    let end = tail.find("\n];")?;
    serde_json::from_str(&tail[..=end + 1]).ok()
}

fn registry() -> Vec<RegistryEndpoint> {
    extract_array(&registry_source(), "ENDPOINTS")
        .expect("api-spec.gen.mjs must export ENDPOINTS as plain JSON")
}

fn by_id(registry: &[RegistryEndpoint]) -> BTreeMap<&str, &RegistryEndpoint> {
    registry
        .iter()
        .map(|endpoint| (endpoint.id.as_str(), endpoint))
        .collect()
}

/// `workspaceId` on the wire is `--workspace-id` on the command line: the npm CLI's rule.
fn to_flag(wire_name: &str) -> String {
    let mut out = String::with_capacity(wire_name.len() + 2);
    for ch in wire_name.chars() {
        if ch.is_ascii_uppercase() {
            out.push('-');
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

/// The wire name a clap argument id stands for: `scheduled_time` → `scheduledTime`, which is
/// exactly what serde's `rename_all = "camelCase"` produces from the same identifier.
fn to_wire(arg_id: &str) -> String {
    let mut out = String::with_capacity(arg_id.len());
    let mut capitalise = false;
    for ch in arg_id.chars() {
        if ch == '_' {
            capitalise = true;
            continue;
        }
        if capitalise {
            out.extend(ch.to_uppercase());
            capitalise = false;
        } else {
            out.push(ch);
        }
    }
    out
}

/// Values this build's domain model has and `apps/web/src/data/api-spec.ts` has not published yet.
///
/// `(command, wire field, value)`. The CLI may be ahead of the registry, never behind. The test
/// fails once the registry publishes a listed value, so entries cannot go stale. Normally empty.
const PENDING_REGISTRY_VALUES: &[(&str, &str, &str)] = &[];

/// The pending values for one command's field, in the order `LedgerEntryType::ALL` declares them.
fn pending_for(command: &str, wire: &str) -> Vec<&'static str> {
    PENDING_REGISTRY_VALUES
        .iter()
        .filter(|(row, field, _)| *row == command && *field == wire)
        .map(|(_, _, value)| *value)
        .collect()
}

/// Arguments that are the CLI's own, not the API's.
///
/// Each is declared in one shared struct in `commands.rs`. `--vicevox` stands for an API field and
/// is checked separately.
const LOCAL_ARGS: &[&str] = &[
    // globals
    "json",
    "key",
    "base",
    "request_timeout",
    "retries",
    "dry_run",
    "quiet",
    "verbose",
    "color",
    "version",
    "help",
    // waiting
    "wait",
    "timeout",
    "poll_interval",
    // idempotency
    "idempotency_key",
    // path parameters, checked as path parameters
    "id",
    "id_flag",
    "month",
    "stage",
    "take",
    // the account shorthand, checked as selectedAccounts
    "vicevox",
    // `lab brief --say`, one more turn appended to `messages`
    "say",
];

/// Flags named apart from their wire field, because a global flag has the field's name.
///
/// `(command, arg id, wire field)`. The npm CLI's `optionOverrides` makes the same rename:
/// `lab run --music-key` is the music `key`, since `--key` is the API key.
const RENAMED_ARGS: &[(&str, &str, &str)] = &[
    ("lab run", "music_key", "key"),
    ("providers add", "provider_key", "key"),
    ("providers update", "provider_key", "key"),
];

/// The wire field an argument sends.
fn wire_for(command: &str, arg_id: &str) -> String {
    RENAMED_ARGS
        .iter()
        .find(|(row, id, _)| *row == command && *id == arg_id)
        .map_or_else(|| to_wire(arg_id), |(_, _, wire)| (*wire).to_owned())
}

fn built_command() -> clap::Command {
    let mut command = Cli::command();
    command.build();
    command
}

fn find<'a>(root: &'a clap::Command, words: &[&str]) -> Option<&'a clap::Command> {
    let mut current = root;
    for word in words {
        current = current.find_subcommand(word)?;
    }
    Some(current)
}

#[test]
fn the_endpoint_table_matches_the_published_registry() {
    let registry = registry();
    assert_eq!(
        registry.len(),
        ENDPOINTS.len(),
        "the published API has {} endpoints and spec.rs has {}",
        registry.len(),
        ENDPOINTS.len()
    );

    for published in &registry {
        let ours = crate::spec::Endpoint::by_id(&published.id)
            .unwrap_or_else(|| panic!("spec.rs has no endpoint {}", published.id));
        assert_eq!(ours.method.as_str(), published.method, "{}", published.id);
        assert_eq!(ours.path, published.path, "{}", published.id);
        assert_eq!(ours.scope, published.scope, "{}", published.id);
        assert_eq!(ours.status, published.status, "{}", published.id);
        assert_eq!(
            ours.rate_limit.as_str(),
            published.rate_limit,
            "{}",
            published.id
        );
        assert_eq!(
            ours.idempotent, published.idempotent,
            "{} disagrees about Idempotency-Key",
            published.id
        );
        assert_eq!(ours.paginated, published.paginated, "{}", published.id);
        // The media type, a `match` on the id in `spec.rs`. A new file-answering endpoint not
        // named in `Endpoint::produces` fails here instead of reaching a JSON parser.
        assert_eq!(
            ours.produces(),
            published.produces.as_deref().unwrap_or("application/json"),
            "{} disagrees about what it answers",
            published.id
        );
        match (&ours.usage, &published.usage) {
            (None, None) => {}
            (Some(mine), Some(theirs)) => assert_eq!(*mine, theirs.per, "{}", published.id),
            (mine, theirs) => panic!("{} uses {mine:?} here and {theirs:?} there", published.id),
        }
    }
}

#[test]
fn every_published_endpoint_is_reachable_from_a_command() {
    let registry = registry();
    let covered: BTreeSet<&str> = COMMAND_ROWS
        .iter()
        .filter(|row| !row.alias)
        .map(|row| row.endpoint)
        .collect();
    let missing: Vec<&str> = registry
        .iter()
        .map(|endpoint| endpoint.id.as_str())
        .filter(|id| !covered.contains(id))
        .collect();
    assert!(missing.is_empty(), "endpoints with no command: {missing:?}");
}

#[test]
fn the_published_language_list_is_the_one_the_api_validates_against() {
    // The site prints `LANGUAGES.length` and the API validates against `Language::ALL`; this
    // checks the published list against the core list, so an unknown language is refused.
    #[derive(Debug, serde::Deserialize)]
    struct RegistryLanguage {
        tag: String,
        name: String,
    }

    let raw = registry_source();
    let published: Vec<RegistryLanguage> = extract_array(&raw, "LANGUAGES")
        .unwrap_or_else(|| panic!("the registry publishes no LANGUAGES array"));

    let ours: BTreeMap<&str, &str> = looptake_core::Language::ALL
        .iter()
        .map(|language| (language.tag, language.name))
        .collect();
    let theirs: BTreeMap<&str, &str> = published
        .iter()
        .map(|language| (language.tag.as_str(), language.name.as_str()))
        .collect();

    assert_eq!(
        ours, theirs,
        "the published language list and the one the API validates against disagree"
    );
    assert!(
        ours.len() >= 40,
        "the site claims 40 languages and the list has {}",
        ours.len()
    );
}

#[test]
fn every_command_in_the_tree_has_a_row_and_every_row_is_a_command() {
    let root = built_command();

    for row in COMMAND_ROWS {
        assert!(
            find(&root, row.words).is_some(),
            "the table names `{}`, which is not a command",
            row.name()
        );
    }

    // `help` is clap's own (and nests: `brand help help`). `version`, `pricing`, `auth login`
    // and `auth logout` make no call; `pricing` is compiled in from `looptake_core::plan`.
    // `auth whoami` is `GET /me` and stays checked.
    let exempt = |words: &[String]| {
        words.iter().any(|word| word == "help")
            || words
                .first()
                .is_some_and(|word| word == "version" || word == "pricing" || word == "plans")
            || matches!(
                words
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .as_slice(),
                ["auth", "login" | "logout"]
            )
    };
    let mut stack: Vec<(Vec<String>, &clap::Command)> = vec![(Vec::new(), &root)];
    while let Some((words, command)) = stack.pop() {
        let mut leaf = true;
        for sub in command.get_subcommands() {
            leaf = false;
            let mut next = words.clone();
            next.push(sub.get_name().to_owned());
            stack.push((next, sub));
        }
        if leaf && !words.is_empty() && !exempt(&words) {
            assert!(
                crate::commands::row_for(&words).is_some(),
                "`{}` is a command with no endpoint in the table",
                words.join(" ")
            );
        }
    }
}

#[test]
fn every_flag_is_a_documented_field_of_the_endpoint_it_calls() {
    let registry = registry();
    let registry = by_id(&registry);
    let root = built_command();

    for row in COMMAND_ROWS {
        let published = registry
            .get(row.endpoint)
            .unwrap_or_else(|| panic!("{} names an unknown endpoint", row.name()));
        let command =
            find(&root, row.words).unwrap_or_else(|| panic!("{} is not a command", row.name()));

        // Query for reads, body for writes: the registry declares a field in exactly one of them.
        let documented: BTreeMap<&str, &RegistryField> = published
            .query
            .iter()
            .chain(published.body.iter())
            .map(|field| (field.name.as_str(), field))
            .collect();

        let mut seen: BTreeSet<String> = BTreeSet::new();
        for arg in command.get_arguments() {
            let id = arg.get_id().as_str();
            if LOCAL_ARGS.contains(&id) {
                continue;
            }
            let wire = wire_for(&row.name(), id);
            let field = documented.get(wire.as_str()).unwrap_or_else(|| {
                panic!(
                    "`{}` has a --{} that {} does not document",
                    row.name(),
                    to_flag(&to_wire(id)),
                    published.id
                )
            });
            seen.insert(wire.clone());

            // The flag and the wire field come from one identifier, so they cannot differ.
            // A positional body field (`looptake create "<prompt>"`) has no flag to compare.
            // A renamed flag is spelled from its own identifier.
            if arg.is_positional() {
                continue;
            }
            assert_eq!(
                arg.get_long(),
                Some(to_flag(&to_wire(id)).as_str()),
                "`{}`: --{} is spelled differently from its wire name {wire}",
                row.name(),
                arg.get_long().unwrap_or_default()
            );

            // `selectedAccounts` is required by the API and optional here, because --vicevox can
            // supply it; `commands.rs` then refuses to send a post with no accounts.
            // `the_account_shorthand_exists_wherever_selected_accounts_does` keeps this list
            // honest. `messages` is optional on `lab brief` because --say can supply the turn;
            // `LabBriefArgs::turns` then refuses to send a brief with none.
            let expected_required = field.required
                && !(matches!(
                    published.id.as_str(),
                    "post-posts" | "post-posts-preview" | "post-posts-import"
                ) && wire == "selectedAccounts")
                && !(published.id == "post-lab-brief" && wire == "messages");
            assert_eq!(
                arg.is_required_set(),
                expected_required,
                "`{}`: --{} is {} here and {} in the registry",
                row.name(),
                to_flag(&wire),
                if arg.is_required_set() {
                    "required"
                } else {
                    "optional"
                },
                if field.required {
                    "required"
                } else {
                    "optional"
                }
            );

            // A closed set the CLI enforces locally costs no round trip; one that disagrees with
            // the registry rejects a value the API would have accepted.
            if field.kind != "boolean"
                && let Some(expected) = &field.values
            {
                let actual: Vec<String> = arg
                    .get_possible_values()
                    .iter()
                    .map(|value| value.get_name().to_owned())
                    .collect();
                let pending = pending_for(&row.name(), &wire);
                let permitted: Vec<String> = expected
                    .iter()
                    .cloned()
                    .chain(pending.iter().map(|value| (*value).to_owned()))
                    .collect();
                assert_eq!(
                    actual,
                    permitted,
                    "`{}`: --{} accepts a different set than the registry documents",
                    row.name(),
                    to_flag(&wire)
                );

                // An exemption the registry has caught up with must be deleted.
                for value in pending {
                    assert!(
                        !expected.iter().any(|documented| documented == value),
                        "`{}`: --{} now publishes `{value}`; delete it from \
                         PENDING_REGISTRY_VALUES",
                        row.name(),
                        to_flag(&wire)
                    );
                }
            }
        }

        let missing: Vec<&str> = documented
            .keys()
            .filter(|name| !seen.contains(**name))
            .copied()
            .collect();
        assert!(
            missing.is_empty(),
            "`{}` has no flag for {missing:?}, which {} documents",
            row.name(),
            published.id
        );
    }
}

#[test]
fn every_renamed_flag_exists_and_its_wire_name_is_a_global_flag() {
    // An entry for a flag that is gone, or for a name no global flag takes, must be deleted.
    let root = built_command();
    for (command, arg_id, wire) in RENAMED_ARGS {
        let words: Vec<&str> = command.split(' ').collect();
        let found = find(&root, &words).unwrap_or_else(|| panic!("`{command}` is not a command"));
        assert!(
            found
                .get_arguments()
                .any(|arg| arg.get_id().as_str() == *arg_id),
            "`{command}` has no {arg_id}; delete it from RENAMED_ARGS"
        );
        assert!(
            found
                .get_arguments()
                .any(|arg| arg.is_global_set() && arg.get_long() == Some(*wire)),
            "--{wire} is not a global flag, so `{command}` can use it; delete it from RENAMED_ARGS"
        );
    }
}

#[test]
fn a_command_takes_an_id_exactly_when_its_endpoint_has_one() {
    let registry = registry();
    let registry = by_id(&registry);
    let root = built_command();

    for row in COMMAND_ROWS {
        let published = registry
            .get(row.endpoint)
            .unwrap_or_else(|| panic!("{} names an unknown endpoint", row.name()));
        let command =
            find(&root, row.words).unwrap_or_else(|| panic!("{} is not a command", row.name()));
        let takes_id = command
            .get_arguments()
            .any(|arg| matches!(arg.get_id().as_str(), "id" | "month"));

        assert_eq!(
            takes_id,
            !published.path_params.is_empty(),
            "`{}` and {} disagree about a path parameter",
            row.name(),
            published.id
        );
        for param in &published.path_params {
            assert!(
                command
                    .get_arguments()
                    .any(|arg| arg.get_id().as_str() == param.name),
                "{} has a path parameter with no command argument",
                published.id
            );
        }
    }
}

#[test]
fn the_account_shorthand_exists_wherever_selected_accounts_does() {
    // The npm CLI derives `--vicevox` for any endpoint that documents `selectedAccounts`; this side
    // declares it per command, so check none is missing. `LOCAL_ARGS` skips it elsewhere.
    let registry = registry();
    let registry = by_id(&registry);
    let root = built_command();

    for row in COMMAND_ROWS {
        let published = registry
            .get(row.endpoint)
            .unwrap_or_else(|| panic!("{} names an unknown endpoint", row.name()));
        let takes_accounts = published
            .body
            .iter()
            .any(|field| field.name == "selectedAccounts");
        if !takes_accounts {
            continue;
        }

        let command =
            find(&root, row.words).unwrap_or_else(|| panic!("{} is not a command", row.name()));
        let flags: BTreeSet<&str> = command
            .get_arguments()
            .filter_map(clap::Arg::get_long)
            .collect();
        assert!(
            flags.contains("vicevox"),
            "`{}` takes selectedAccounts, so it must offer --vicevox the way the npm CLI does",
            row.name()
        );
    }
}

#[test]
fn only_the_endpoints_that_honour_the_header_are_sent_one() {
    // The CLI derives an `Idempotency-Key` from `endpoint.idempotent`, so this is the rule that
    // decides whether a retry replays or publishes twice.
    let registry = registry();
    let published_idempotent: BTreeSet<&str> = registry
        .iter()
        .filter(|endpoint| endpoint.idempotent)
        .map(|endpoint| endpoint.id.as_str())
        .collect();
    let ours: BTreeSet<&str> = ENDPOINTS
        .iter()
        .filter(|endpoint| endpoint.idempotent)
        .map(|endpoint| endpoint.id)
        .collect();
    assert_eq!(ours, published_idempotent);
    assert!(
        !published_idempotent.is_empty(),
        "the registry must mark the paid POSTs idempotent"
    );
}

#[test]
fn the_idempotency_and_wait_flags_are_offered_exactly_where_they_do_something() {
    // `--wait` and `--idempotency-key` must exist only where they apply, as in the npm CLI.
    let registry = registry();
    let registry = by_id(&registry);
    let root = built_command();

    for row in COMMAND_ROWS {
        let published = registry
            .get(row.endpoint)
            .unwrap_or_else(|| panic!("{} names an unknown endpoint", row.name()));
        let command =
            find(&root, row.words).unwrap_or_else(|| panic!("{} is not a command", row.name()));
        let has = |id: &str| {
            command
                .get_arguments()
                .any(|arg| arg.get_id().as_str() == id)
        };

        assert_eq!(
            has("idempotency_key"),
            published.idempotent,
            "`{}` offers --idempotency-key and {} does not honour it (or the reverse)",
            row.name(),
            published.id
        );
        assert_eq!(
            has("wait"),
            row.wait.is_some(),
            "`{}` offers --wait with nothing to poll (or the reverse)",
            row.name()
        );
    }
}

#[test]
fn every_wait_command_polls_something_the_api_can_answer() {
    // A 202 means the work continues; every such endpoint needs a wait mode.
    let registry = registry();
    let waits: BTreeMap<&str, bool> = COMMAND_ROWS
        .iter()
        .map(|row| (row.endpoint, row.wait.is_some()))
        .collect();
    for endpoint in registry.iter().filter(|endpoint| endpoint.status == 202) {
        assert_eq!(
            waits.get(endpoint.id.as_str()),
            Some(&true),
            "{} answers 202 and its command cannot wait",
            endpoint.id
        );
    }
}

#[test]
fn the_two_spellings_of_a_name_are_derived_from_one_identifier() {
    // `to_wire` mirrors serde's camelCase and `to_flag` the npm CLI's `toFlag`; every other
    // assertion depends on them.
    assert_eq!(to_wire("scheduled_time"), "scheduledTime");
    assert_eq!(to_wire("tiktok_options"), "tiktokOptions");
    assert_eq!(to_wire("url"), "url");
    assert_eq!(to_flag("scheduledTime"), "scheduled-time");
    assert_eq!(to_flag("tiktokOptions"), "tiktok-options");
    assert_eq!(to_flag("url"), "url");
}

#[test]
fn the_registry_still_carries_the_whole_contract() {
    // Guard the fixture: without methods or scopes, the assertions above pass vacuously.
    let registry = registry();
    assert_eq!(registry.len(), 170);
    assert!(registry.iter().any(|e| e.method == Method::Patch.as_str()));
    assert!(registry.iter().any(|e| e.usage.is_some()));
    assert!(registry.iter().any(|e| !e.path_params.is_empty()));
    assert!(registry.iter().any(|e| e.status == 202));
    // And the media type, or the `produces` assertion above would pass vacuously.
    assert!(registry.iter().any(|e| e.produces.is_some()));
}
