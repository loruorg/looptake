//! Two audiences, two streams.
//!
//! With `--json`, stdout carries exactly one value: the API envelope, pretty-printed, then a
//! newline. Every human word, including progress while waiting, goes to stderr. Without
//! `--json`, stdout carries the formatted result. The streams are a trait so tests can assert
//! on the split.

use std::fmt;
use std::io::{IsTerminal as _, Write as _};
use std::sync::{Arc, Mutex};

use serde_json::Value;

use crate::exit::CliError;

/// Somewhere a line of text goes.
pub trait Sink: Send + Sync + fmt::Debug {
    /// Write one line. The implementation appends the newline if the text lacks one.
    fn write_line(&self, text: &str);

    /// Whether this stream is a terminal, which decides colour when nothing else does.
    fn is_terminal(&self) -> bool {
        false
    }
}

/// The process's stdout.
#[derive(Debug, Clone, Copy, Default)]
pub struct Stdout;

impl Sink for Stdout {
    fn write_line(&self, text: &str) {
        let mut handle = std::io::stdout().lock();
        // A failed write to stdout is a closed pipe (`looptake posts list | head`); the exit code
        // already carries the outcome.
        let _ = handle.write_all(text.as_bytes());
        if !text.ends_with('\n') {
            let _ = handle.write_all(b"\n");
        }
        let _ = handle.flush();
    }

    fn is_terminal(&self) -> bool {
        std::io::stdout().is_terminal()
    }
}

/// The process's stderr.
#[derive(Debug, Clone, Copy, Default)]
pub struct Stderr;

impl Sink for Stderr {
    fn write_line(&self, text: &str) {
        let mut handle = std::io::stderr().lock();
        let _ = handle.write_all(text.as_bytes());
        if !text.ends_with('\n') {
            let _ = handle.write_all(b"\n");
        }
        let _ = handle.flush();
    }

    fn is_terminal(&self) -> bool {
        std::io::stderr().is_terminal()
    }
}

/// A stream a test can read back.
#[derive(Debug, Default)]
pub struct Buffer {
    text: Mutex<String>,
}

impl Buffer {
    /// Everything written so far.
    ///
    /// Recovers from a poisoned lock so the real assertion failure is the one reported.
    #[must_use]
    pub fn contents(&self) -> String {
        match self.text.lock() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }
}

impl Sink for Buffer {
    fn write_line(&self, text: &str) {
        let mut guard = match self.text.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.push_str(text);
        if !text.ends_with('\n') {
            guard.push('\n');
        }
    }
}

const RESET: &str = "\u{1b}[0m";
const BOLD: &str = "\u{1b}[1m";
const DIM: &str = "\u{1b}[2m";
const RED: &str = "\u{1b}[31m";
const YELLOW: &str = "\u{1b}[33m";

/// Where every line of this invocation's output goes.
#[derive(Debug, Clone)]
pub struct Output {
    /// Whether stdout is machine-readable. Public because the dispatcher branches on it.
    pub json: bool,
    quiet: bool,
    color: bool,
    out: Arc<dyn Sink>,
    err: Arc<dyn Sink>,
}

impl Output {
    /// `color: None` means "decide from the stream", which is the default a terminal expects.
    pub fn new(
        out: Arc<dyn Sink>,
        err: Arc<dyn Sink>,
        json: bool,
        quiet: bool,
        color: Option<bool>,
        no_color_env: bool,
    ) -> Self {
        let color = match color {
            Some(false) => false,
            // NO_COLOR applies only when `--color` was not given, as in the npm CLI.
            Some(true) => true,
            None => !no_color_env && out.is_terminal(),
        };
        Self {
            json,
            quiet,
            color,
            out,
            err,
        }
    }

    fn paint(&self, code: &str, text: &str) -> String {
        if self.color {
            format!("{code}{text}{RESET}")
        } else {
            text.to_owned()
        }
    }

    /// A response body that is a file, written to stdout as it arrived.
    ///
    /// Never reached under `--json`; the dispatcher refuses that combination before the request.
    pub fn file(&self, body: &str) {
        self.out.write_line(body);
    }

    /// The one thing an agent reads. Called at most once per invocation.
    pub fn result(&self, envelope: &Value) {
        if self.json {
            match serde_json::to_string_pretty(envelope) {
                Ok(text) => self.out.write_line(&text),
                // Unreachable for a `Value`; still print an envelope on the parsed stream.
                Err(err) => self.out.write_line(&format!("{{\"success\":false,\"error\":{{\"type\":\"internal_error\",\"message\":\"{err}\"}}}}")),
            }
            return;
        }
        self.out.write_line(&render_envelope(envelope, self.color));
    }

    /// A result the command formatted itself, still under the two-stream rule.
    pub fn result_human(&self, envelope: &Value, human: &str) {
        if self.json {
            self.result(envelope);
            return;
        }
        self.out.write_line(human);
    }

    /// Plain text for stdout in human mode; moved to stderr under `--json` so stdout stays
    /// parseable.
    pub fn say(&self, text: &str) {
        if self.json {
            self.err.write_line(text);
            return;
        }
        self.out.write_line(text);
    }

    /// Progress and context. Always stderr, so it can never contaminate a parsed stdout.
    pub fn note(&self, text: &str) {
        if self.quiet {
            return;
        }
        let painted = self.paint(DIM, text);
        self.err.write_line(&painted);
    }

    /// Something worth knowing that is not a failure. Not silenced by `--quiet`.
    pub fn warn(&self, text: &str) {
        let label = self.paint(YELLOW, "warning");
        self.err.write_line(&format!("{label} {text}"));
    }

    /// Errors print human on stderr; under `--json` the failure envelope also goes to stdout so
    /// an agent can branch on `error.type`.
    pub fn fail(&self, error: &CliError) {
        if self.json {
            self.result(&error.envelope());
        }
        let label = self.paint(RED, "error");
        let kind = self.paint(DIM, &format!(" ({})", error.kind.as_str()));
        self.err
            .write_line(&format!("{label}{kind} {}", error.message));
        if let Some(hint) = &error.hint {
            let painted = self.paint(DIM, &format!("  {hint}"));
            self.err.write_line(&painted);
        }
    }
}

// ─────────────────────────── human rendering ───────────────────────────

const MAX_CELL: usize = 44;
const MAX_COLUMNS: usize = 7;

/// Columns that identify a row (id, status) come before ones that describe it (caption).
const RANK: [&str; 15] = [
    "id",
    "name",
    "status",
    "renderStatus",
    "platform",
    "handle",
    "format",
    "scheduledTime",
    "createdAt",
    "title",
    "kind",
    "url",
    "type",
    "score",
    "views",
];

fn rank(key: &str) -> usize {
    RANK.iter()
        .position(|candidate| *candidate == key)
        .unwrap_or(RANK.len() + 1)
}

fn truncate(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        return flat;
    }
    let kept: String = flat.chars().take(max.saturating_sub(1)).collect();
    format!("{kept}…")
}

/// Values a table can show in one cell. Anything else becomes a summary.
fn cell(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => "-".to_owned(),
        Some(Value::String(s)) => truncate(s, MAX_CELL),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Array(items)) => {
            if items
                .iter()
                .all(|item| !item.is_object() && !item.is_array())
            {
                let joined = items.iter().map(scalar_text).collect::<Vec<_>>().join(", ");
                truncate(&joined, MAX_CELL)
            } else {
                format!(
                    "{} item{}",
                    items.len(),
                    if items.len() == 1 { "" } else { "s" }
                )
            }
        }
        Some(Value::Object(_)) => "{…}".to_owned(),
    }
}

fn scalar_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn pad_end(text: &str, width: usize) -> String {
    let len = text.chars().count();
    format!("{text}{}", " ".repeat(width.saturating_sub(len)))
}

/// A list of objects as a fixed-width table, widest-useful columns first.
#[must_use]
pub fn render_table(rows: &[Value], color: bool) -> String {
    if rows.is_empty() {
        return "(nothing)".to_owned();
    }

    let mut columns: Vec<String> = Vec::new();
    for row in rows {
        if let Value::Object(map) = row {
            for key in map.keys() {
                if !columns.iter().any(|existing| existing == key) {
                    columns.push(key.clone());
                }
            }
        }
    }
    if columns.is_empty() {
        // A list of scalars is not a table: print one line each.
        return rows.iter().map(scalar_text).collect::<Vec<_>>().join("\n");
    }

    let mut ranked: Vec<String> = columns.clone();
    ranked.sort_by_key(|key| rank(key));
    ranked.truncate(MAX_COLUMNS);
    let ordered: Vec<String> = columns
        .iter()
        .filter(|key| ranked.contains(key))
        .cloned()
        .collect();

    let widths: Vec<usize> = ordered
        .iter()
        .map(|key| {
            let header = key.chars().count();
            rows.iter()
                .map(|row| cell(row.get(key)).chars().count())
                .chain(std::iter::once(header))
                .max()
                .unwrap_or(header)
        })
        .collect();

    let line = |cells: &[String]| -> String {
        cells
            .iter()
            .enumerate()
            .map(|(index, text)| pad_end(text, widths.get(index).copied().unwrap_or(0)))
            .collect::<Vec<_>>()
            .join("  ")
            .trim_end()
            .to_owned()
    };

    let head = line(&ordered);
    let mut out = vec![if color {
        format!("{BOLD}{head}{RESET}")
    } else {
        head
    }];
    for row in rows {
        let cells: Vec<String> = ordered.iter().map(|key| cell(row.get(key))).collect();
        out.push(line(&cells));
    }
    let hidden = columns.len() - ordered.len();
    if hidden > 0 {
        let note = format!(
            "+{hidden} more field{} per row (use --json)",
            if hidden == 1 { "" } else { "s" }
        );
        out.push(if color {
            format!("{DIM}{note}{RESET}")
        } else {
            note
        });
    }
    out.join("\n")
}

/// One object as `key: value` lines, with nested lists rendered as tables.
#[must_use]
pub fn render_object(value: &Value, indent: &str, color: bool, depth: usize) -> String {
    let Value::Object(map) = value else {
        return scalar_text(value);
    };
    let dim = |text: &str| {
        if color {
            format!("{DIM}{text}{RESET}")
        } else {
            text.to_owned()
        }
    };

    let mut lines: Vec<String> = Vec::new();
    for (key, raw) in map {
        match raw {
            Value::Array(items) if items.iter().any(Value::is_object) => {
                lines.push(format!("{indent}{}:", dim(key)));
                let table = render_table(items, color);
                for line in table.lines() {
                    lines.push(format!("{indent}  {line}"));
                }
            }
            Value::Object(_) if depth >= 2 => {
                // Past three levels a block is unreadable; use `--json`.
                lines.push(format!(
                    "{indent}{}: {}",
                    dim(key),
                    truncate(&raw.to_string(), MAX_CELL * 2)
                ));
            }
            Value::Object(_) => {
                lines.push(format!("{indent}{}:", dim(key)));
                lines.push(render_object(raw, &format!("{indent}  "), color, depth + 1));
            }
            _ => lines.push(format!("{indent}{}: {}", dim(key), block_cell(raw))),
        }
    }
    lines.join("\n")
}

/// A block has room a table cell does not, so long strings survive here.
fn block_cell(value: &Value) -> String {
    match value {
        Value::Null => "-".to_owned(),
        Value::Array(items) if items.is_empty() => "(none)".to_owned(),
        Value::Array(items) => items.iter().map(scalar_text).collect::<Vec<_>>().join(", "),
        other => scalar_text(other),
    }
}

/// The default human rendering of a success envelope.
#[must_use]
pub fn render_envelope(envelope: &Value, color: bool) -> String {
    let mut parts: Vec<String> = Vec::new();
    match envelope.get("data") {
        Some(Value::Array(items)) => parts.push(render_table(items, color)),
        Some(object @ Value::Object(_)) => parts.push(render_object(object, "", color, 0)),
        Some(other) => parts.push(scalar_text(other)),
        None => {}
    }

    if let Some(page) = envelope.get("pagination") {
        let text = format!(
            "page {}/{}, {} total",
            block_cell(page.get("page").unwrap_or(&Value::Null)),
            block_cell(page.get("pages").unwrap_or(&Value::Null)),
            block_cell(page.get("total").unwrap_or(&Value::Null))
        );
        parts.push(if color {
            format!("{DIM}{text}{RESET}")
        } else {
            text
        });
    }
    parts.retain(|part| !part.is_empty());
    parts.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn output(json: bool) -> (Output, Arc<Buffer>, Arc<Buffer>) {
        let out = Arc::new(Buffer::default());
        let err = Arc::new(Buffer::default());
        let output = Output::new(out.clone(), err.clone(), json, false, Some(false), true);
        (output, out, err)
    }

    #[test]
    fn json_mode_puts_the_envelope_on_stdout_and_everything_human_on_stderr() {
        let (output, out, err) = output(true);
        output.note("waiting for the render");
        output.warn("this took a while");
        output.result(&json!({"success": true, "data": {"id": "post_1"}}));

        let stdout = out.contents();
        assert_eq!(
            serde_json::from_str::<Value>(&stdout).expect("stdout must parse as one JSON value"),
            json!({"success": true, "data": {"id": "post_1"}})
        );
        assert!(err.contents().contains("waiting for the render"));
        assert!(err.contents().contains("this took a while"));
        assert!(!stdout.contains("waiting"));
    }

    #[test]
    fn a_failure_under_json_still_leaves_stdout_parseable() {
        let (output, out, err) = output(true);
        output.fail(&CliError::usage("--count must be at most 10").with_hint("Try --count 10."));
        let envelope: Value = serde_json::from_str(&out.contents()).expect("stdout parses");
        assert_eq!(envelope["error"]["type"], json!("invalid_input"));
        assert!(err.contents().contains("Try --count 10."));
    }

    #[test]
    fn quiet_silences_progress_but_never_errors() {
        let out = Arc::new(Buffer::default());
        let err = Arc::new(Buffer::default());
        let output = Output::new(out, err.clone(), false, true, Some(false), true);
        output.note("still working");
        output.fail(&CliError::failure("boom"));
        assert!(!err.contents().contains("still working"));
        assert!(err.contents().contains("boom"));
    }

    #[test]
    fn a_list_becomes_a_table_with_the_identifying_columns_first() {
        let rows = json!([
            {"caption": "a very long caption that would push the id off the screen", "id": "post_1", "status": "scheduled"},
            {"caption": "another", "id": "post_2", "status": "posted"},
        ]);
        let table = render_table(rows.as_array().expect("array"), false);
        let header = table.lines().next().expect("a header");
        // `caption` is not ranked, so it sorts last.
        assert!(header.starts_with("caption"), "{header}");
        assert!(table.contains("post_1"));
        assert!(table.contains("scheduled"));
    }

    #[test]
    fn a_wide_row_says_how_much_it_is_hiding() {
        let mut row = serde_json::Map::new();
        for index in 0..12 {
            row.insert(format!("field{index}"), json!(index));
        }
        let table = render_table(&[Value::Object(row)], false);
        assert!(
            table.contains("+5 more fields per row (use --json)"),
            "{table}"
        );
    }

    #[test]
    fn an_empty_list_says_so_rather_than_printing_nothing() {
        assert_eq!(render_table(&[], false), "(nothing)");
    }

    #[test]
    fn pagination_is_reported_under_the_table() {
        let envelope = json!({
            "success": true,
            "data": [{"id": "post_1"}],
            "pagination": {"total": 42, "page": 1, "limit": 20, "pages": 3},
        });
        let text = render_envelope(&envelope, false);
        assert!(text.ends_with("page 1/3, 42 total"), "{text}");
    }

    #[test]
    fn a_nested_object_is_indented_and_a_deep_one_is_summarised() {
        let envelope = json!({
            "success": true,
            "data": {
                "id": "ws_1",
                "brandContext": {"identity": "Northwind", "palette": {"deep": {"deeper": "#fff"}}},
            },
        });
        let text = render_envelope(&envelope, false);
        assert!(text.contains("brandContext:"), "{text}");
        assert!(text.contains("  identity: Northwind"), "{text}");
        assert!(text.contains("{\"deeper\":\"#fff\"}"), "{text}");
    }

    #[test]
    fn colour_is_off_when_no_color_is_set_even_on_a_terminal() {
        let out = Arc::new(Buffer::default());
        let err = Arc::new(Buffer::default());
        let output = Output::new(out, err.clone(), false, false, None, true);
        output.note("dim me");
        assert_eq!(err.contents(), "dim me\n");
    }

    #[test]
    fn a_long_cell_is_truncated_with_an_ellipsis_on_a_character_boundary() {
        // Slicing by byte would panic: at the limit in characters, past it in bytes.
        let text = truncate(&"é".repeat(80), MAX_CELL);
        assert_eq!(text.chars().count(), MAX_CELL);
        assert!(text.ends_with('…'));
    }
}
