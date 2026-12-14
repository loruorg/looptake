//! Checks that every recurring job can always queue its successor.
//!
//! There is no cron: a recurring job queues its own successor, so a run that ends without one ends
//! the schedule silently. Three ways that happens: (1) the successor's dedupe key equals the
//! running job's (checked at runtime by [`a_claimed_recurring_job_can_still_queue_the_next_one`]);
//! (2) a `return` or `?` above the enqueue; (3) a fallible call above it (both checked statically
//! by [`every_recurring_job_queues_its_successor_before_anything_can_end_the_run`]). Modules are
//! discovered off disk and must be listed in [`declared`]. Not covered: Postgres itself (the memory
//! store models the dedupe index), generation three, or a kind passed in from elsewhere.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use looptake_core::{Platform, TeamId, TrendKind};
use looptake_db::jobs::NewJob;
use looptake_providers::ProviderError;

use crate::error::WorkerError;
use crate::harness::{Harness, job, team};
use crate::jobs::{JobKind, dispatch};
use crate::ports::{JobQueue as _, TrendObservation};

// The table. One row per module the scanner is allowed to find.

/// Where a recurring job's own enqueue sits relative to anything that can end the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Position {
    /// The successor is queued before anything in `run` that can return or fail, except a `?` that
    /// re-derives the job row (`payload(job)?`, `team(job)?`; see [`worst_position`]). The runtime
    /// test runs the successor row itself, so a bad payload or team still fails a test.
    AboveEverythingFallible,
    /// Declared exception: the successor's slot is not knowable until a fallible call has answered.
    BelowAFallibleRead {
        /// Why the slot cannot be computed before the call. Read by a reviewer, not by the test.
        why: &'static str,
    },
}

/// A job that queues its own next run.
struct Recurring {
    /// The kind it consumes and the kind it queues.
    kind: JobKind,
    /// The payload a scheduler would send, as JSON text.
    payload: &'static str,
    /// Put the world in the state this job needs to complete a full run.
    seed: fn(&Harness),
    /// Where its enqueue sits, declared here and checked against the source.
    position: Position,
}

/// What a self-enqueueing module is.
enum Shape {
    /// The successor is the schedule. The whole invariant applies.
    Recurring(Recurring),
    /// The successor is a different unit of work and the chain terminates.
    Terminating {
        /// Why "it must queue a successor of its own" is not true of this one.
        why: &'static str,
    },
    /// The successor is a later try of the same unit, queued only while the unit cannot start yet.
    /// One namespace, but every key it mints carries `counter`, which each try raises by one, so
    /// the successor's key is never the key its producer holds.
    Waiting {
        /// Why this is a wait and not a schedule.
        why: &'static str,
        /// The payload field each try raises by one, as the key names it.
        counter: &'static str,
    },
}

/// One module's declaration.
struct Declared {
    /// The file name in `src/jobs/`, as the scanner finds it on disk.
    module: &'static str,
    /// What it is.
    shape: Shape,
}

/// The team anchor `usage.period` needs before it can compute a boundary at all.
///
/// Mid-January, so exactly one boundary has passed by the harness epoch of 2026-03-01T09:00Z.
const PERIOD_ANCHOR: &str = "2026-01-15T09:00:00Z";

/// Every self-enqueueing module, and what it claims about itself.
/// A `Vec`, not a `const`: seeds are closures and payloads are JSON. Discovery is off disk, so a
/// module missing from here is a failing test.
fn declared() -> Vec<Declared> {
    vec![
        Declared {
            module: "analytics.rs",
            shape: Shape::Recurring(Recurring {
                kind: JobKind::Analytics,
                payload: "{}",
                // Empty on purpose: a run that finds nothing must still schedule the next one.
                seed: |_| {},
                position: Position::AboveEverythingFallible,
            }),
        },
        Declared {
            module: "reconcile.rs",
            shape: Shape::Recurring(Recurring {
                kind: JobKind::Reconcile,
                payload: "{}",
                // Empty on purpose: finding nothing is this repair job's normal outcome.
                seed: |_| {},
                position: Position::AboveEverythingFallible,
            }),
        },
        Declared {
            module: "brand_refresh.rs",
            shape: Shape::Recurring(Recurring {
                kind: JobKind::BrandRefresh,
                payload: "{}",
                // Empty on purpose: contexts go stale only after thirty days, so most runs find
                // nothing.
                seed: |_| {},
                position: Position::AboveEverythingFallible,
            }),
        },
        Declared {
            module: "automation_sweep.rs",
            shape: Shape::Recurring(Recurring {
                kind: JobKind::AutomationSweep,
                payload: "{}",
                // Empty on purpose: most runs complete nothing.
                seed: |_| {},
                position: Position::AboveEverythingFallible,
            }),
        },
        Declared {
            module: "trends.rs",
            shape: Shape::Recurring(Recurring {
                kind: JobKind::Trends,
                payload: "{}",
                seed: |h| {
                    h.feed.set(
                        Platform::TikTok,
                        vec![TrendObservation {
                            kind: TrendKind::Hashtag,
                            title: "#SmallBusiness".to_owned(),
                            metric: 1_000,
                        }],
                    );
                },
                position: Position::AboveEverythingFallible,
            }),
        },
        Declared {
            module: "session.rs",
            shape: Shape::Recurring(Recurring {
                kind: JobKind::SessionSweep,
                payload: "{}",
                // Empty on purpose: nothing is old enough to delete in a test, and that is the run
                // that matters.
                seed: |_| {},
                position: Position::AboveEverythingFallible,
            }),
        },
        Declared {
            module: "period.rs",
            shape: Shape::Recurring(Recurring {
                kind: JobKind::Period,
                payload: "{}",
                seed: |h| {
                    h.store.seed_team(team(), instant(PERIOD_ANCHOR));
                },
                position: Position::BelowAFallibleRead {
                    why: "the successor is due at the team's period boundary, which is derived from \
                          the allowance only the store holds; queuing a guess would reset that \
                          team's meter on the wrong day for ever",
                },
            }),
        },
        Declared {
            module: "email.rs",
            shape: Shape::Terminating {
                why: "a fan-out: one `email.notify` job queues one `email.send` per recipient, \
                      and a send queues nothing",
            },
        },
        Declared {
            module: "lab_item.rs",
            shape: Shape::Waiting {
                why: "a wait, not a schedule: a `lab.item` job that finds its team at the \
                      parallel-job limit queues one more try of the same item, and the chain ends \
                      when the item starts or finishes",
                counter: "waits",
            },
        },
        Declared {
            module: "lab_chain.rs",
            shape: Shape::Waiting {
                why: "a wait, not a schedule: a `lab.chain` job that finds a step of its plan still \
                      running queues one more look at the same plan, and the chain ends when the \
                      plan succeeds or fails",
                counter: "ticks",
            },
        },
        Declared {
            module: "production.rs",
            shape: Shape::Waiting {
                why: "a wait, not a schedule: a `production.advance` job that finds a stage or a \
                      take of its production still running queues one more look at the same \
                      production, and the chain ends when nothing runs",
                counter: "ticks",
            },
        },
        Declared {
            module: "webhook.rs",
            shape: Shape::Terminating {
                why: "a fan-out, not a schedule: one `webhook.deliver` job reads the subscriptions \
                      and queues one delivery job per endpoint, and a delivery job queues nothing. \
                      The chain is one level deep and ends by itself",
            },
        },
    ]
}

// The scanner. Plain text matching, guarded by fixtures and minimum counts.

/// The directory every consumer lives in.
fn jobs_dir() -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/jobs")
}

/// What opens a consumer's test module, and therefore what ends its shipping code.
///
/// Not the bare attribute: `mod.rs` declares this module as `#[cfg(test)] mod recurrence;` above
/// `dispatch`, so cutting there would drop the dispatcher.
const TEST_MODULE: &str = "#[cfg(test)]\nmod tests";

/// Every `src/jobs/*.rs` by file name, with everything from `mod tests` cut away.
///
/// The cut keeps test fixtures (which build `NewJob`s of their own kind) out of the scan.
fn shipping_sources() -> BTreeMap<String, String> {
    let dir = jobs_dir();
    let mut entries: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("src/jobs must be readable")
        .map(|entry| entry.expect("a readable dir entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
        .collect();
    entries.sort();

    entries
        .into_iter()
        .map(|path| {
            let name = path
                .file_name()
                .and_then(|value| value.to_str())
                .expect("a utf-8 module name")
                .to_owned();
            let source = std::fs::read_to_string(&path).expect("a readable module");
            let shipping = source
                .split_once(TEST_MODULE)
                .map_or(source.clone(), |(head, _)| head.to_owned());
            (name, shipping)
        })
        .collect()
}

/// Which [`JobKind`] variants each module consumes, read out of `dispatch`'s own match arms.
///
/// The match arms are the one place that maps a kind to its module.
fn dispatch_map(mod_rs: &str) -> BTreeMap<String, BTreeSet<String>> {
    let mut map: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for line in mod_rs.lines() {
        let line = line.trim();
        if !line.starts_with("JobKind::") || !line.contains("=>") || !line.contains("::run") {
            continue;
        }
        let Some((left, right)) = line.split_once("=>") else {
            continue;
        };
        let variant: String = left
            .trim()
            .trim_start_matches("JobKind::")
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        let module: String = right
            .trim()
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        if !variant.is_empty() && !module.is_empty() {
            map.entry(module).or_default().insert(variant);
        }
    }
    map
}

/// Whether a module's shipping code goes anywhere near the queue.
///
/// The gate in front of discovery. A hook rather than the type name `NewJob`, so a job that queues
/// through a shared helper is still found. Not dropped entirely: `publish.rs` and `release.rs` name
/// their own kind without queueing anything.
///
/// Still evades it: a module that queues its own kind through a helper in another module whose
/// name contains neither `queue` nor `enqueue`, in a file that never writes `NewJob`.
fn names_the_queue(code: &str) -> bool {
    ["NewJob", "enqueue", "queue"]
        .into_iter()
        .any(|hook| code.contains(hook))
}

/// Every place a module that goes near the queue names a kind it is itself the consumer of.
///
/// Empty means it enqueues nothing of its own kind.
///
/// Broader than the literal `kind: JobKind::X` on purpose: any mention of its own kind (enum path
/// or wire string) in a file that names the queue counts. A false positive costs a row in
/// [`declared`]; a false negative costs the invariant. Every site is returned, in both spellings,
/// because the module's position is the worst of its sites: a mention above the enqueue must not
/// hide it.
fn own_kind_sites(source: &str, own: &BTreeSet<String>) -> Vec<usize> {
    const NEEDLE: &str = "JobKind::";

    let code = without_comments(source);
    if !names_the_queue(&code) {
        return Vec::new();
    }
    let mut sites = Vec::new();
    let mut at = 0_usize;
    while let Some(found) = code[at..].find(NEEDLE) {
        let start = at + found;
        let variant: String = code[start + NEEDLE.len()..]
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        if own.contains(&variant) {
            sites.push(start);
        }
        at = start + NEEDLE.len();
    }
    if !sites.is_empty() {
        return sites;
    }

    // `NewJob.kind` is a `String`, so the wire name is the other spelling. Its offset may land in
    // `dedupe_key` rather than the builder, which makes the position scan fail loudly; that is
    // correct. Every occurrence, as in the enum branch (see [`FIXTURE_WIRE_NAMED_EARLY`]).
    JobKind::ALL
        .into_iter()
        .filter(|kind| own.contains(&format!("{kind:?}")))
        .flat_map(|kind| occurrences(&code, kind.as_str()))
        .collect()
}

/// Every offset at which `needle` occurs in `code` **as a whole wire name**.
///
/// A wire name is a dotted token, so the match needs a boundary: `post.published` (a webhook event)
/// must not count as `post.publish` (a job kind).
fn occurrences(code: &str, needle: &str) -> Vec<usize> {
    let boundary = |c: char| !(c.is_alphanumeric() || c == '_' || c == '.' || c == '-');
    let mut found = Vec::new();
    let mut at = 0_usize;
    while let Some(offset) = code[at..].find(needle) {
        let start = at + offset;
        let after = code[start + needle.len()..].chars().next();
        let before = code[..start].chars().next_back();
        if after.is_none_or(boundary) && before.is_none_or(boundary) {
            found.push(start);
        }
        at = start + needle.len();
    }
    found
}

/// Every module that queues a job of a kind it will itself receive.
fn self_enqueueing(
    sources: &BTreeMap<String, String>,
    dispatch: &BTreeMap<String, BTreeSet<String>>,
) -> BTreeSet<String> {
    sources
        .iter()
        .filter(|(name, source)| {
            let stem = name.trim_end_matches(".rs");
            dispatch
                .get(stem)
                .is_some_and(|own| !own_kind_sites(source, own).is_empty())
        })
        .map(|(name, _)| name.clone())
        .collect()
}

/// Every top-level `fn` in a source, as (offset of its first line, that line).
///
/// Column zero means top level; the sources here are already cut at the test module.
fn top_level_fns(source: &str) -> Vec<(usize, &str)> {
    let mut found = Vec::new();
    let mut offset = 0_usize;
    for line in source.lines() {
        if is_fn_line(line) {
            found.push((offset, line));
        }
        offset += line.len() + 1;
    }
    found
}

/// Whether a line opens a top-level function definition.
fn is_fn_line(line: &str) -> bool {
    if line.starts_with(char::is_whitespace) || !line.contains("fn ") {
        return false;
    }
    line.split_whitespace()
        .take_while(|word| *word != "fn")
        .all(|word| {
            matches!(word, "pub" | "async" | "const" | "unsafe" | "extern")
                || word.starts_with("pub(")
        })
}

/// A function's name, from its signature line.
fn fn_name(signature: &str) -> String {
    signature
        .split_once("fn ")
        .map_or_else(String::new, |(_, rest)| {
            rest.chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect()
        })
}

/// A region with its line comments blanked out.
///
/// Blanked byte for byte so offsets stay valid. A `//` after a colon is kept, so URLs in strings
/// survive; a `//` in any other string literal would be blanked. The clean fixture puts `return`
/// and `.await` in a comment so a scanner that stopped stripping fails.
fn without_comments(region: &str) -> String {
    let mut bytes = region.as_bytes().to_vec();
    let mut line_start = 0_usize;
    for line in region.lines() {
        if let Some((at, _)) = line
            .match_indices("//")
            .find(|(at, _)| *at == 0 || line.as_bytes()[at - 1] != b':')
        {
            // From an ASCII `/` to the end of the line, so no multi-byte character is ever split.
            for byte in &mut bytes[line_start + at..line_start + line.len()] {
                *byte = b' ';
            }
        }
        line_start += line.len() + 1;
    }
    String::from_utf8(bytes).unwrap_or_else(|_| region.to_owned())
}

/// What sits between the top of `run` and the enqueue of the module's own kind.
#[derive(Debug, PartialEq, Eq)]
enum Above {
    /// Nothing that can end the run, as far as this scan can see (see [`worst_position`]).
    Nothing,
    /// An awaited call: route 3, legitimate only when declared.
    AnAwaitedCall(String),
    /// A `?` on a plain call that does not re-derive the job row: route 2 one function down.
    AFallibleCall(String),
    /// A `return`: route 2, never exempt.
    AReturn(String),
    /// The builder is a closure `run` binds. A closure runs where it is called, so the text above
    /// where it is written proves nothing. See [`closure_bound_above`].
    InAClosure(String),
    /// The enqueue exists but `run` does not call it directly. Refused rather than analysed.
    NotCalledFromRun(String),
    /// The module has no top-level `fn run`.
    NoRun,
    /// The module queues nothing of its own kind.
    NoEnqueue,
}

impl Above {
    /// How bad this position is, so the worst of a module's sites is the one reported.
    ///
    /// Declaration order. An unexcused `?` outranks an awaited call (route 3 has a declared
    /// exemption, route 2 none); a builder `run` never reaches outranks both.
    const fn severity(&self) -> u8 {
        match self {
            Self::NoEnqueue => 0,
            Self::Nothing => 1,
            Self::AnAwaitedCall(_) => 2,
            Self::AFallibleCall(_) => 3,
            Self::AReturn(_) => 4,
            Self::InAClosure(_) => 5,
            Self::NotCalledFromRun(_) => 6,
            Self::NoRun => 7,
        }
    }
}

/// Where a module's own-kind enqueue sits inside `run`: the **worst** of every site it has.
///
/// It recognises three things that can end a run above the enqueue: a `return`, an awaited call,
/// and a `?` on a plain call. A `?` is allowed when the call's only argument is `job`
/// (`payload(job)?`, `team(job)?`): it re-derives the row the previous generation wrote, and
/// [`a_claimed_recurring_job_can_still_queue_the_next_one`] runs that row. Not seen: hazards inside
/// such a call, macros, and the call graph past one level (refused rather than guessed).
fn worst_position(source: &str, own: &BTreeSet<String>) -> Above {
    let sites = own_kind_sites(source, own);
    if sites.is_empty() {
        return Above::NoEnqueue;
    }
    sites
        .into_iter()
        .map(|site| position_of(source, site))
        .max_by_key(Above::severity)
        .unwrap_or(Above::NoEnqueue)
}

/// Where one site sits inside `run`.
fn position_of(source: &str, literal: usize) -> Above {
    // Blank comments once, keeping offsets, so a comment naming the builder is not taken as the
    // call.
    let code = without_comments(source);
    let functions = top_level_fns(&code);
    let Some((_, builder_signature)) = functions.iter().rev().find(|(start, _)| *start < literal)
    else {
        return Above::NoRun;
    };
    let builder = fn_name(builder_signature);

    let Some((run_start, _)) = functions.iter().find(|(_, sig)| sig.contains("fn run(")) else {
        return Above::NoRun;
    };
    let run_end = functions
        .iter()
        .map(|(start, _)| *start)
        .find(|start| *start > *run_start)
        .unwrap_or(code.len());

    // Either `run` builds the job itself or calls the builder directly; anything else is refused.
    let call = if builder == "run" {
        // A closure runs where it is called, so it is refused like a helper.
        if let Some(name) = closure_bound_above(code.get(*run_start..literal).unwrap_or_default()) {
            return Above::InAClosure(name);
        }
        literal
    } else {
        match code[*run_start..run_end].find(&format!("{builder}(")) {
            Some(offset) => *run_start + offset,
            None => return Above::NotCalledFromRun(builder),
        }
    };

    let region = &code[*run_start..call];
    if let Some(at) = region.find("return ") {
        return Above::AReturn(excerpt(region, at));
    }
    if let Some(at) = region.find(".await") {
        return Above::AnAwaitedCall(excerpt(region, at));
    }
    if let Some(at) = unexcused_try(region) {
        return Above::AFallibleCall(excerpt(region, at));
    }
    Above::Nothing
}

/// The name of a closure `run` binds above the builder, if it binds one.
///
/// `let successor = || NewJob { … };` runs where it is called, not where it is written, so the text
/// above it proves nothing. Only a `let` binding counts (so `.unwrap_or_else(|_| …)` does not). Any
/// closure bound above an inline builder is refused; the fix is to call a builder function.
/// See [`FIXTURE_IN_A_CLOSURE`].
fn closure_bound_above(region: &str) -> Option<String> {
    region.lines().find_map(|line| {
        let (name, tail) = line.trim_start().strip_prefix("let ")?.split_once('=')?;
        let tail = tail.trim_start();
        if !tail.strip_prefix("move ").unwrap_or(tail).starts_with('|') {
            return None;
        }
        // `let successor: Builder = || …` binds the same closure; the ascription is not the name.
        let name = name
            .split(':')
            .next()
            .unwrap_or(name)
            .trim()
            .trim_start_matches("mut ")
            .trim();
        (!name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_'))
            .then(|| name.to_owned())
    })
}

/// The first `?` in a region that is not a re-derivation from the job row.
///
/// String literals are skipped, so a `?` in a message is not a control-flow claim.
fn unexcused_try(region: &str) -> Option<usize> {
    let mut line_start = 0_usize;
    for line in region.lines() {
        let mut in_string = false;
        let mut escaped = false;
        for (at, character) in line.char_indices() {
            match character {
                _ if escaped => escaped = false,
                '\\' if in_string => escaped = true,
                '"' => in_string = !in_string,
                '?' if !in_string && !derived_from_the_job_row(&line[..at]) => {
                    return Some(line_start + at);
                }
                _ => {}
            }
        }
        line_start += line.len() + 1;
    }
    None
}

/// Whether the call a `?` follows takes nothing but the job row.
///
/// `payload(job)?` and `team(job)?`, the prelude every consumer opens with. See [`worst_position`].
fn derived_from_the_job_row(before: &str) -> bool {
    let Some(inner) = before.trim_end().strip_suffix(')') else {
        return false;
    };
    let bytes = inner.as_bytes();
    let mut depth = 1_usize;
    let mut at = inner.len();
    while at > 0 {
        at -= 1;
        match bytes[at] {
            b')' => depth += 1,
            b'(' => {
                depth -= 1;
                if depth == 0 {
                    return matches!(inner[at + 1..].trim(), "job" | "&job");
                }
            }
            _ => {}
        }
    }
    false
}

/// The line `at` falls on, trimmed, so a failure names the statement rather than an offset.
fn excerpt(code: &str, at: usize) -> String {
    code[..at]
        .rfind('\n')
        .map_or(code, |start| &code[start + 1..])
        .lines()
        .next()
        .unwrap_or_default()
        .trim()
        .to_owned()
}

/// Every dedupe-key namespace a module mints, as the literal prefix before the first `{}`.
///
/// A `format!` whose text before the first placeholder is non-empty, ends in `:` and has no
/// whitespace: every key in this crate, and no log message.
fn key_prefixes(source: &str) -> BTreeSet<String> {
    key_literals(source)
        .iter()
        .map(|literal| literal.split('{').next().unwrap_or_default().to_owned())
        .collect()
}

/// Every whole `format!` literal in `source` that mints a key, as [`key_prefixes`] finds them.
fn key_literals(source: &str) -> Vec<String> {
    let mut found = Vec::new();
    let code = without_comments(source);
    for piece in code.split("format!(") {
        let Some(open) = piece.find('"') else {
            continue;
        };
        // Only a literal opening the macro immediately; anything else is a later argument.
        if piece[..open].chars().any(|c| !c.is_whitespace()) {
            continue;
        }
        let Some(close) = piece[open + 1..].find('"') else {
            continue;
        };
        let literal = &piece[open + 1..open + 1 + close];
        let prefix = literal.split('{').next().unwrap_or_default();
        if !prefix.is_empty() && prefix.ends_with(':') && !prefix.contains(char::is_whitespace) {
            found.push(literal.to_owned());
        }
    }
    found
}

// Fixtures. The scanner is asserted against each shape it claims to see, in both directions.

/// A recurring consumer written the way this invariant wants one, in miniature.
///
/// The comment names `return` and `.await` on purpose, so a scanner that stopped stripping
/// comments would fail on this fixture.
const FIXTURE_CLEAN: &str = "\
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    let input: Payload = payload(job)?;
    // Queued first so a return or a .await below cannot take the schedule with it.
    enqueue_next(context, job).await?;
    let rows = context.widgets.stale(team).await?;
    Ok(serde_json::json!({ \"rows\": rows.len() }))
}

async fn enqueue_next(context: &WorkerContext, job: &Job) -> WorkerResult<()> {
    let new = NewJob {
        kind: JobKind::Widget.as_str().to_owned(),
        dedupe_key: Some(format!(\"widget.tick:{slot}\")),
    };
    context.queue.enqueue(None, &new).await?;
    Ok(())
}
";

/// Route 2: the enqueue below a terminal return.
const FIXTURE_BELOW_A_RETURN: &str = "\
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    let input: Payload = payload(job)?;
    if input.readings.is_empty() {
        return Err(WorkerError::skipped(\"nothing was available\"));
    }
    enqueue_next(context, job).await?;
    Ok(serde_json::json!({}))
}

async fn enqueue_next(context: &WorkerContext, job: &Job) -> WorkerResult<()> {
    let new = NewJob {
        kind: JobKind::Widget.as_str().to_owned(),
        dedupe_key: Some(format!(\"widget.tick:{slot}\")),
    };
    context.queue.enqueue(None, &new).await?;
    Ok(())
}
";

/// Route 3: the enqueue below a fallible read.
const FIXTURE_BELOW_AN_AWAIT: &str = "\
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    let stale = context.widgets.stale(team, cutoff, limit).await?;
    enqueue_next(context, job).await?;
    Ok(serde_json::json!({ \"considered\": stale.len() }))
}

async fn enqueue_next(context: &WorkerContext, job: &Job) -> WorkerResult<()> {
    let new = NewJob {
        kind: JobKind::Widget.as_str().to_owned(),
        dedupe_key: Some(format!(\"widget.tick:{slot}\")),
    };
    context.queue.enqueue(None, &new).await?;
    Ok(())
}
";

/// The call-graph hole: the enqueue is clean where it stands and `run` never reaches it directly.
const FIXTURE_IN_A_HELPER: &str = "\
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    let swept = sweep(context, job).await?;
    Ok(serde_json::json!({ \"swept\": swept }))
}

async fn sweep(context: &WorkerContext, job: &Job) -> WorkerResult<usize> {
    let rows = context.widgets.stale(team).await?;
    enqueue_next(context, job).await?;
    Ok(rows.len())
}

async fn enqueue_next(context: &WorkerContext, job: &Job) -> WorkerResult<()> {
    let new = NewJob {
        kind: JobKind::Widget.as_str().to_owned(),
        dedupe_key: Some(format!(\"widget.tick:{slot}\")),
    };
    context.queue.enqueue(None, &new).await?;
    Ok(())
}
";

/// Route 2 with the `return` moved one function down.
///
/// `requested` returns `WorkerError::skipped`, which completes the job, so the chain stops. The
/// `payload(job)?` above it is allowed and must not be what trips.
const FIXTURE_BELOW_A_SYNC_GUARD: &str = "\
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    let input: Payload = payload(job)?;
    let platforms = requested(&input)?;
    enqueue_next(context, job).await?;
    Ok(serde_json::json!({ \"platforms\": platforms.len() }))
}

async fn enqueue_next(context: &WorkerContext, job: &Job) -> WorkerResult<()> {
    let new = NewJob {
        kind: JobKind::Widget.as_str().to_owned(),
        dedupe_key: Some(format!(\"widget.tick:{slot}\")),
    };
    context.queue.enqueue(None, &new).await?;
    Ok(())
}
";

/// The enqueue is below a `return`, and `run` names its own kind above it for an innocent reason.
/// Reading only the first site would measure the `label` line and call the module clean.
const FIXTURE_MENTIONED_EARLY: &str = "\
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    let label = JobKind::Widget.as_str();
    let rows = context.widgets.stale(team).await?;
    if rows.is_empty() {
        return Err(WorkerError::skipped(\"nothing was available\"));
    }
    enqueue_next(context, job).await?;
    Ok(serde_json::json!({ \"kind\": label }))
}

async fn enqueue_next(context: &WorkerContext, job: &Job) -> WorkerResult<()> {
    let new = NewJob {
        kind: JobKind::Widget.as_str().to_owned(),
        dedupe_key: Some(format!(\"widget.tick:{slot}\")),
    };
    context.queue.enqueue(None, &new).await?;
    Ok(())
}
";

/// [`FIXTURE_MENTIONED_EARLY`] in the wire-string spelling (`NewJob.kind` is a `String`): a log
/// field naming the kind above a `return` must not be the site that gets measured.
const FIXTURE_WIRE_NAMED_EARLY: &str = "\
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    tracing::info!(kind = \"trends.refresh\", \"starting\");
    if input.paused {
        return Err(WorkerError::skipped(\"this tenant is paused\"));
    }
    enqueue_next(context, job).await?;
    Ok(serde_json::json!({}))
}

async fn enqueue_next(context: &WorkerContext, job: &Job) -> WorkerResult<()> {
    let new = NewJob {
        kind: \"trends.refresh\".to_owned(),
        dedupe_key: Some(format!(\"trends.refresh:{slot}\")),
    };
    context.queue.enqueue(None, &new).await?;
    Ok(())
}
";

/// The builder written as a closure `run` binds at the top and calls at the bottom, with a terminal
/// `return` in between. See [`closure_bound_above`].
const FIXTURE_IN_A_CLOSURE: &str = "\
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    let successor = || NewJob {
        kind: JobKind::Widget.as_str().to_owned(),
        dedupe_key: Some(format!(\"widget.tick:{slot}\")),
    };
    if input.paused {
        return Err(WorkerError::skipped(\"this tenant is paused\"));
    }
    context.queue.enqueue(None, &successor()).await?;
    Ok(serde_json::json!({}))
}
";

/// A recurring consumer whose own kind arrives from somewhere else, so this file never names it.
/// Discovery cannot see it; only [`declared`] stands behind it.
const FIXTURE_KIND_FROM_ELSEWHERE: &str = "\
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    crate::jobs::queue_recurring(context, KIND, interval).await?;
    let rows = context.widgets.stale(team).await?;
    Ok(serde_json::json!({ \"rows\": rows.len() }))
}
";

/// The builder in a helper every recurring consumer shares, so this file never says `NewJob`.
const FIXTURE_SHARED_BUILDER: &str = "\
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    enqueue_next(context, job).await?;
    let rows = context.widgets.stale(team).await?;
    Ok(serde_json::json!({ \"rows\": rows.len() }))
}

async fn enqueue_next(context: &WorkerContext, job: &Job) -> WorkerResult<()> {
    let at = crate::jobs::next_slot(None, interval, context.now());
    crate::jobs::queue_recurring(context, JobKind::Widget, at, format!(\"widget.tick:{at}\")).await
}
";

/// A consumer that names its own kind and never touches the queue: why the gate in
/// [`names_the_queue`] cannot be deleted. There is no honest [`Shape`] for it.
const FIXTURE_NAMES_ITS_KIND_ONLY: &str = "\
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    let kind = JobKind::Widget;
    Ok(serde_json::json!({ \"kind\": kind.as_str() }))
}
";

/// A consumer that queues somebody else's kind, which is `render.rs` and `launch.rs`.
const FIXTURE_OTHER_KIND: &str = "\
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    let new = NewJob {
        kind: JobKind::Publish.as_str().to_owned(),
        dedupe_key: Some(format!(\"post.publish:{post_id}\")),
    };
    context.queue.enqueue(None, &new).await?;
    Ok(serde_json::json!({}))
}
";

// Fixture plumbing shared by the runtime cases.

/// An instant, or a panic naming the literal that is wrong.
fn instant(rfc3339: &str) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::parse_from_rfc3339(rfc3339).map_or_else(
        |error| panic!("`{rfc3339}` is not an instant: {error}"),
        |value| value.with_timezone(&chrono::Utc),
    )
}

/// The team a case's job carries. Only the trend refresh carries none.
fn anchor_of(kind: JobKind) -> Option<TeamId> {
    kind.needs_team().then(team)
}

/// A harness with this case's world already in it.
fn seeded(case: &Recurring) -> Harness {
    let h = Harness::new();
    (case.seed)(&h);
    h
}

/// The payload a scheduler would send this case, parsed.
fn payload_of(case: &Recurring) -> serde_json::Value {
    serde_json::from_str(case.payload)
        .unwrap_or_else(|error| panic!("`{}` is not a payload: {error}", case.payload))
}

/// Every recurring case, with its declared module name for failure messages.
fn recurring_cases() -> Vec<(&'static str, Recurring)> {
    declared()
        .into_iter()
        .filter_map(|row| match row.shape {
            Shape::Recurring(case) => Some((row.module, case)),
            Shape::Terminating { .. } | Shape::Waiting { .. } => None,
        })
        .collect()
}

// The gates.

#[test]
fn the_dispatch_parse_accounts_for_every_kind_this_worker_runs() {
    // Every later test depends on the module-to-kind map read off `dispatch`. If the arms stop
    // matching this parse, discovery finds nothing and every gate passes vacuously; full coverage
    // of `JobKind::ALL` makes that a loud failure.
    let sources = shipping_sources();
    let mod_rs = sources
        .get("mod.rs")
        .expect("src/jobs/mod.rs must be readable");
    let map = dispatch_map(mod_rs);

    let dispatched: BTreeSet<String> = map.values().flatten().cloned().collect();
    for kind in JobKind::ALL {
        let variant = format!("{kind:?}");
        assert!(
            dispatched.contains(&variant),
            "`dispatch` has no arm this parse can read for `JobKind::{variant}`; the scanner in \
             `jobs::recurrence` reads those arms to decide which module owns which kind, and a \
             parse that stops matching makes every check in that module vacuous"
        );
    }
    assert_eq!(
        dispatched.len(),
        JobKind::ALL.len(),
        "the parse found kinds `JobKind::ALL` does not list: {dispatched:?}"
    );
}

#[test]
fn the_source_scanner_can_still_see_each_shape_it_is_looking_for() {
    // A scanner that stops matching keeps passing over nothing, so every shape it claims to
    // recognise is asserted here, including shapes the tree does not contain.
    let own: BTreeSet<String> = ["Widget".to_owned()].into_iter().collect();

    assert_eq!(
        worst_position(FIXTURE_CLEAN, &own),
        Above::Nothing,
        "the clean shape must read as clean — comments about `return` and `.await` included, and \
         the `payload(job)?` prelude every consumer opens with"
    );
    assert!(
        matches!(
            worst_position(FIXTURE_BELOW_A_RETURN, &own),
            Above::AReturn(_)
        ),
        "route 2's shape — `trends.refresh` returned `skipped` above its own enqueue"
    );
    assert!(
        matches!(
            worst_position(FIXTURE_BELOW_AN_AWAIT, &own),
            Above::AnAwaitedCall(_)
        ),
        "route 3's shape — `analytics.poll` queued below a store read"
    );
    assert!(
        matches!(
            worst_position(FIXTURE_IN_A_HELPER, &own),
            Above::NotCalledFromRun(_)
        ),
        "an enqueue `run` does not reach itself is refused rather than analysed"
    );
    assert!(
        matches!(
            worst_position(FIXTURE_BELOW_A_SYNC_GUARD, &own),
            Above::AFallibleCall(_)
        ),
        "route 2 with the `return` one function down. This read as `Nothing` until a fourth \
         recurring job written that way passed all eight gates"
    );
    assert!(
        matches!(
            worst_position(FIXTURE_MENTIONED_EARLY, &own),
            Above::AReturn(_)
        ),
        "the position of a module is the worst of its sites, not the first: naming the kind above \
         the enqueue must not move the site being measured to the top of `run`"
    );
    assert!(
        matches!(
            worst_position(FIXTURE_IN_A_CLOSURE, &own),
            Above::InAClosure(_)
        ),
        "a builder bound as a closure runs where it is called, not where it is written. This read \
         as `Nothing` — with a terminal `return` between the binding and the call — until a fourth \
         recurring job written that way passed all eight gates and the whole worker suite"
    );
    assert_eq!(
        worst_position(FIXTURE_OTHER_KIND, &own),
        Above::NoEnqueue,
        "queuing somebody else's kind is not self-enqueueing and is not this invariant's business"
    );

    // The wire-string spelling is measured the same way: every site, worst-of. Uses `Trends`,
    // because that branch resolves through `JobKind::ALL`.
    let trends: BTreeSet<String> = ["Trends".to_owned()].into_iter().collect();
    assert_eq!(
        own_kind_sites(FIXTURE_WIRE_NAMED_EARLY, &trends).len(),
        3,
        "the log line, the builder and the key — or the worst-of below is choosing from one"
    );

    // A longer wire name that starts with a shorter one is a different kind: `post.published` is a
    // webhook event, `post.publish` a job kind. The fix is a boundary, not an allow list.
    let publish_kinds: BTreeSet<String> = ["Publish".to_owned()].into_iter().collect();
    assert!(
        own_kind_sites(
            "let event = Some(\"post.published\"); let q = queue; NewJob { }",
            &publish_kinds
        )
        .is_empty(),
        "`post.published` was read as the job kind `post.publish`"
    );
    // And the real name still matches, or the boundary has turned the scan off.
    assert_eq!(
        own_kind_sites(
            "let kind = \"post.publish\".to_owned(); let q = queue; NewJob { }",
            &publish_kinds
        )
        .len(),
        1,
        "the boundary refused a genuine wire-name site"
    );
    assert!(
        matches!(
            worst_position(FIXTURE_WIRE_NAMED_EARLY, &trends),
            Above::AReturn(_)
        ),
        "`FIXTURE_MENTIONED_EARLY` in the spelling `NewJob.kind` invites, since it is a `String`. \
         This branch took only the first site, so the log line at the top of `run` was what got \
         measured and route 2 walked past every gate here"
    );

    // And the discovery half, which decides whether a module is looked at at all.
    let publish: BTreeSet<String> = ["Publish".to_owned()].into_iter().collect();
    assert!(!own_kind_sites(FIXTURE_CLEAN, &own).is_empty());
    assert!(own_kind_sites(FIXTURE_OTHER_KIND, &own).is_empty());
    assert!(!own_kind_sites(FIXTURE_OTHER_KIND, &publish).is_empty());
    assert!(
        !own_kind_sites(FIXTURE_SHARED_BUILDER, &own).is_empty(),
        "a builder shared between the recurring consumers is the obvious refactor once four files \
         hold the same twelve lines, and gating discovery on the word `NewJob` made a job written \
         that way invisible to every check here"
    );
    assert!(
        own_kind_sites(FIXTURE_NAMES_ITS_KIND_ONLY, &own).is_empty(),
        "and the gate cannot simply be deleted: a module that names its own kind while queueing \
         nothing has no honest `Shape` to declare"
    );
    assert!(
        own_kind_sites(FIXTURE_KIND_FROM_ELSEWHERE, &own).is_empty(),
        "the hole, asserted rather than described: discovery needs a file that goes near the queue \
         *and* names a kind it consumes, so a module whose kind arrives from another module — a \
         shared const, a macro, a helper's argument — is invisible here on one coincidence and not \
         three. `declared` is the only thing standing behind it"
    );
    assert_eq!(
        own_kind_sites(FIXTURE_MENTIONED_EARLY, &own).len(),
        2,
        "both sites, or the worst-of them above is choosing from one"
    );

    // And the key-namespace half, which is all that stands behind a `Terminating` claim.
    assert_eq!(
        key_prefixes(FIXTURE_CLEAN),
        ["widget.tick:".to_owned()].into_iter().collect(),
        "a log message must not read as a key namespace, and a key must not be missed"
    );
}

#[test]
fn every_job_that_queues_its_own_kind_is_declared_here() {
    // Discovery is off disk, so a new recurring job is found and fails here until it is declared.
    let sources = shipping_sources();
    let mod_rs = sources
        .get("mod.rs")
        .expect("src/jobs/mod.rs must be readable");
    let dispatch = dispatch_map(mod_rs);

    // The test-module cut must have happened, or test fixtures read as shipping code.
    for module in dispatch.keys() {
        let path = jobs_dir().join(format!("{module}.rs"));
        let whole = std::fs::read_to_string(&path).expect("a readable consumer");
        assert!(
            whole.contains(TEST_MODULE),
            "`src/jobs/{module}.rs` has no `{TEST_MODULE}`, so `shipping_sources` cut nothing off \
             it and its test fixtures are being scanned as production code"
        );
    }

    let found = self_enqueueing(&sources, &dispatch);

    // A minimum first, so a scanner that stopped matching fails instead of passing over nothing.
    assert!(
        found.len() >= 5,
        "only {} modules were found queuing their own kind; the scanner stopped matching: {found:?}",
        found.len()
    );

    let declared = declared();
    for module in &found {
        assert!(
            declared.iter().any(|row| row.module == module),
            "`src/jobs/{module}` queues a job of a kind it consumes itself, and nothing in \
             `jobs::recurrence::declared` says what it is. Add a row. If the successor is that \
             job's own next run, declare `Shape::Recurring` with a seed and a `Position` and the \
             three routes below are then checked for it; if the chain terminates — a fan-out, like \
             `webhook.rs` — declare `Shape::Terminating` with the reason; if it is a later try of \
             the same unit, like `lab_item.rs`, declare `Shape::Waiting` with its try counter"
        );
    }
    for row in &declared {
        assert!(
            found.contains(row.module),
            "`jobs::recurrence::declared` still carries `{}`, which no longer queues its own kind. \
             A row for a job that cannot have this defect makes the count guard above weaker than \
             it reads",
            row.module
        );
    }
}

#[test]
fn every_recurring_job_queues_its_successor_before_anything_can_end_the_run() {
    // Routes 2 and 3 are about position, which a source scan can decide. Route 1 is checked at
    // runtime below. Moving `trends.rs`'s enqueue below its `skipped` return must fail this with
    // `AReturn`; moving `analytics.rs`'s below `stale_analytics` with `AnAwaitedCall`.
    let sources = shipping_sources();
    let mod_rs = sources
        .get("mod.rs")
        .expect("src/jobs/mod.rs must be readable");
    let dispatch = dispatch_map(mod_rs);

    for row in declared() {
        let source = sources
            .get(row.module)
            .unwrap_or_else(|| panic!("`src/jobs/{}` must be readable", row.module));
        let own = dispatch
            .get(row.module.trim_end_matches(".rs"))
            .unwrap_or_else(|| panic!("`dispatch` names no kind for `{}`", row.module));

        match row.shape {
            Shape::Recurring(case) => {
                let found = worst_position(source, own);
                match case.position {
                    Position::AboveEverythingFallible => assert_eq!(
                        found,
                        Above::Nothing,
                        "`{}` declares its enqueue above everything fallible and it is not. A \
                         `return` there ends the schedule on the first empty run; an awaited call \
                         there ends it on the first outage that outlasts `max_attempts`; \
                         `NotCalledFromRun` means the enqueue is behind a helper and `InAClosure` \
                         that it is behind a closure, and in both the scan cannot see what is \
                         above the point it actually runs at, so it refuses rather than guesses — \
                         put the builder in a function `run` calls. Otherwise move the enqueue up, \
                         or declare \
                         `Position::BelowAFallibleRead` with the reason the successor's slot \
                         cannot be computed without it",
                        row.module
                    ),
                    Position::BelowAFallibleRead { why } => {
                        assert!(
                            !why.trim().is_empty(),
                            "`{}` claims an exemption with no reason on it",
                            row.module
                        );
                        assert!(
                            matches!(found, Above::AnAwaitedCall(_)),
                            "`{}` declares its enqueue below a fallible read and the source says \
                             {found:?}. There is no exemption for a `return` above an enqueue — \
                             nothing needs to return before scheduling — and an exemption nothing \
                             uses should be deleted rather than left as an allowance",
                            row.module
                        );
                    }
                }
            }
            Shape::Terminating { why } => {
                assert!(
                    !why.trim().is_empty(),
                    "`{}` claims to terminate with no reason on it",
                    row.module
                );
                // A terminating fan-out must queue its successor under a different key namespace
                // from its own. A recurring job mints exactly one namespace (see
                // `jobs::next_slot`), so it cannot pass this.
                let prefixes = key_prefixes(source);
                assert!(
                    prefixes.len() >= 2,
                    "`{}` is declared as terminating, which is only safe while the key it queues \
                     its successor under cannot be the key its producer is holding — and it mints \
                     {prefixes:?}. One namespace is a recurrence, not a fan-out: declare \
                     `Shape::Recurring` instead",
                    row.module
                );
            }
            Shape::Waiting { why, counter } => {
                assert!(
                    !why.trim().is_empty(),
                    "`{}` claims to wait with no reason on it",
                    row.module
                );
                let keys = key_literals(source);
                let placeholder = format!("{{{counter}}}");
                assert!(
                    !keys.is_empty() && keys.iter().all(|key| key.contains(&placeholder)),
                    "`{}` is declared as waiting, which is only safe while every key it mints \
                     counts the tries, so the successor's key cannot be the one its producer is \
                     holding. Its keys are {keys:?} and none may lack `{placeholder}`",
                    row.module
                );
                assert!(
                    source.contains(&format!("{counter}.saturating_add(1)")),
                    "`{}` must raise `{counter}` by one for each try, or two tries share a key",
                    row.module
                );
            }
        }
    }
}

#[tokio::test]
async fn a_claimed_recurring_job_can_still_queue_the_next_one() {
    // Route 1, generically. Other consumer tests run a `Job` the queue never saw, so the successor
    // always lands. Here: run once, then queue that successor row unaltered as a claimed job at its
    // own slot, and require it to queue one of its own. The row is replayed whole, so a successor
    // payload that does not reschedule also fails. Nothing hard-codes a key format.
    for (module, case) in recurring_cases() {
        let discovery = seeded(&case);
        let delivery = job(case.kind, anchor_of(case.kind), payload_of(&case));
        // Outcome ignored: a job that queues its successor first may fail afterwards.
        let _ = dispatch(&discovery.context, &delivery).await;

        let queued = discovery.store.enqueued_of(case.kind.as_str());
        assert_eq!(
            queued.len(),
            1,
            "`{module}` queued {} successors on an ordinary run; there is no schedule to test",
            queued.len()
        );
        let key = queued[0]
            .dedupe_key
            .clone()
            .unwrap_or_else(|| panic!("`{module}` queues its successor under no dedupe key, so an \
                                       operator's hand-queued run starts a second self-perpetuating \
                                       chain that nothing can ever collapse"));
        let slot = queued[0].run_at;
        let successor = queued[0].clone();

        // A fresh world where the successor is claimed at the instant its key names, as in
        // production.
        let live = seeded(&case);
        live.clock.set(slot);
        live.store
            .enqueue(
                successor.team_id,
                &NewJob {
                    id: looptake_core::JobId::from_uuid(uuid::Uuid::from_u128(0x9101)),
                    // Every field is the module's own output; none may be written by hand.
                    workspace_id: successor.workspace_id,
                    kind: successor.kind.clone(),
                    payload: successor.payload.clone(),
                    run_at: Some(slot),
                    priority: Some(successor.priority),
                    max_attempts: Some(successor.max_attempts),
                    dedupe_key: Some(key.clone()),
                },
            )
            .await
            .expect("the predecessor is queued");

        live.worker()
            .run_once()
            .await
            .expect("the loop ran")
            .unwrap_or_else(|| panic!("`{module}`'s predecessor was never claimed"));

        let after = live.store.enqueued_of(case.kind.as_str());
        assert_eq!(
            after.len(),
            2,
            "`{module}`: the claimed job and the successor it queued. The successor here is this \
             module's own row, replayed — so one row means either its key was swallowed by the one \
             its producer was holding (`looptake_enqueue_job` returns an id and inserts nothing), or \
             the payload it handed on is one that does not reschedule. Either way generation three \
             does not exist and this job never runs again"
        );
        assert_ne!(
            after[1].dedupe_key, after[0].dedupe_key,
            "`{module}`: the successor's key equals the running job's, which is the whole defect"
        );
        assert!(
            after[1].run_at > slot,
            "`{module}`: the successor is due at {}, which is not after the slot {slot} its \
             producer was claimed at — a key naming that instant is one the producer could hold",
            after[1].run_at
        );
    }
}

#[tokio::test]
async fn two_deliveries_of_one_recurring_job_queue_one_successor() {
    // Why the key is a slot, not a fresh id: a reclaimed job runs twice, and a key that differs
    // every time would start two chains that never converge, doubling the tenant's rate for ever.
    for (module, case) in recurring_cases() {
        let h = seeded(&case);
        let delivery = job(case.kind, anchor_of(case.kind), payload_of(&case));

        let _ = dispatch(&h.context, &delivery).await;

        // The twin lands at a different instant inside the same slot. Different, because two
        // deliveries at one instant agree whatever the key; same slot, because that is where a
        // reclaimed twin lands. The distance is half the gap to the successor's slot, read off the
        // queue, so it fits any grid (`post.reconcile` runs every fifteen minutes).
        let queued_first = h.store.enqueued_of(case.kind.as_str());
        let gap = queued_first.first().map_or_else(
            || chrono::TimeDelta::hours(2),
            |first| first.run_at - h.now(),
        );
        let advance = gap / 2;
        assert!(
            advance > chrono::TimeDelta::zero(),
            "`{module}`: the successor is due {gap} from now, so there is no instant strictly \
             inside this slot to deliver the twin at, and this test would silently degrade into \
             the same-instant case it exists to rule out"
        );
        h.advance(advance);
        let _ = dispatch(&h.context, &delivery).await;

        let queued = h.store.enqueued_of(case.kind.as_str());
        assert_eq!(
            queued.len(),
            1,
            "`{module}` queued {} successors for two deliveries of one job. Two chains for one \
             subject is a permanent doubling, not a transient one",
            queued.len()
        );
    }
}

#[tokio::test]
async fn a_failure_below_the_enqueue_never_costs_the_recurrence() {
    // Route 3's effect: a job buried after retries of a failing read must already have queued its
    // successor. The run must actually fail, or the case proves nothing.
    for (module, case) in recurring_cases() {
        let h = seeded(&case);
        h.store
            .push_failure(WorkerError::Provider(ProviderError::Timeout {
                provider: "postgres",
                timeout: std::time::Duration::from_secs(5),
            }));

        let outcome = dispatch(
            &h.context,
            &job(case.kind, anchor_of(case.kind), payload_of(&case)),
        )
        .await;
        let error = outcome.err().unwrap_or_else(|| {
            panic!(
                "`{module}` succeeded with a store failure scripted, so this case never reached a \
                 fallible call and proves nothing. Give it a seed that does"
            )
        });

        match case.position {
            Position::AboveEverythingFallible => {
                assert_eq!(
                    h.store.enqueued_of(case.kind.as_str()).len(),
                    1,
                    "`{module}` lost its successor to an outage ({error}). The retry of *this* run \
                     and the next scheduled run are different things, and only the first survives \
                     being buried"
                );
            }
            Position::BelowAFallibleRead { .. } => {
                // The exemption's price: the failure above the enqueue must be retriable, so only
                // an exhausted retry budget can end the schedule.
                assert!(
                    error.is_retriable(),
                    "`{module}` queues below a fallible call, so its recurrence rests entirely on \
                     that call's failure being retried — and this one is terminal: {error}"
                );
                assert!(
                    !error.completes_job(),
                    "`{module}` treats the failure above its enqueue as a completed job, so the \
                     job is never retried and the schedule ends here: {error}"
                );
            }
        }
    }
}

#[tokio::test]
async fn a_run_with_nothing_to_do_still_leaves_the_next_one_behind_it() {
    // Route 2's effect: a run that finds nothing (empty world) must still queue its successor.
    // Jobs declared `BelowAFallibleRead` are skipped; their bound is checked in the test above.
    for (module, case) in recurring_cases() {
        if matches!(case.position, Position::BelowAFallibleRead { .. }) {
            continue;
        }
        let h = Harness::new();
        let outcome = dispatch(
            &h.context,
            &job(case.kind, anchor_of(case.kind), payload_of(&case)),
        )
        .await;

        assert_eq!(
            h.store.enqueued_of(case.kind.as_str()).len(),
            1,
            "`{module}` found nothing to do and left nothing behind it, so it never runs again. \
             The run ended with {}",
            outcome.map_or_else(|error| error.to_string(), |value| value.to_string())
        );
    }
}
