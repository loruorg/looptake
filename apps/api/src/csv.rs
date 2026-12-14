//! The CSV writer and reader.
//!
//! Every field is quoted per RFC 4180 and records end with CRLF, so a caption's own bare `\n`
//! never splits a record. A field whose first character is `=`, `+`, `-`, `@`, TAB, CR or `'`
//! gets one leading apostrophe so a spreadsheet does not run it as a formula; the apostrophe is in
//! the set so the escape stays invertible. A BOM is written first so Excel reads UTF-8.

/// The byte-order mark, so Excel reads the file as UTF-8. See the module docs.
pub const BOM: &str = "\u{feff}";

/// The record separator. CRLF, per RFC 4180; see the module docs for what it buys.
const RECORD_SEPARATOR: &str = "\r\n";

/// The reason [`read`] gives for a file with more records than it was allowed.
///
/// Public so the caller can tell this refusal from the syntax errors by identity: only this one
/// must name the ceiling and a way under it, and only the caller knows what the limit means.
pub const TOO_MANY_RECORDS: &str = "more rows than one import may carry";

/// The characters that make a leading position dangerous in a spreadsheet.
///
/// The apostrophe is in this list and is not a formula trigger. It is here so the escape is
/// invertible: without it, an escaped `=1+1` and a genuine `'=1+1` would encode identically and
/// [`unescape`] would have to guess.
const FORMULA_TRIGGERS: [char; 7] = ['=', '+', '-', '@', '\t', '\r', '\''];

/// Neutralise a value that a spreadsheet would otherwise execute.
///
/// Invertible by [`unescape`].
#[must_use]
pub fn escape(value: &str) -> String {
    if value.starts_with(FORMULA_TRIGGERS) {
        let mut out = String::with_capacity(value.len() + 1);
        out.push('\'');
        out.push_str(value);
        out
    } else {
        value.to_owned()
    }
}

/// One CSV field: escaped, then quoted, with inner quotes doubled.
#[must_use]
pub fn field(value: &str) -> String {
    let escaped = escape(value);
    let mut out = String::with_capacity(escaped.len() + 2);
    out.push('"');
    for ch in escaped.chars() {
        if ch == '"' {
            out.push('"');
        }
        out.push(ch);
    }
    out.push('"');
    out
}

/// Accumulates rows into one file.
///
/// A `String`, not a stream: the caller caps the result size, so the file is always bounded.
#[derive(Debug, Default)]
pub struct Writer {
    out: String,
}

impl Writer {
    /// A new file, with the byte-order mark already written.
    #[must_use]
    pub fn new() -> Self {
        Self {
            out: BOM.to_owned(),
        }
    }

    /// Append one record.
    pub fn row<S: AsRef<str>>(&mut self, cells: impl IntoIterator<Item = S>) {
        let mut first = true;
        for cell in cells {
            if !first {
                self.out.push(',');
            }
            first = false;
            self.out.push_str(&field(cell.as_ref()));
        }
        self.out.push_str(RECORD_SEPARATOR);
    }

    /// The finished file.
    #[must_use]
    pub fn finish(self) -> String {
        self.out
    }
}

// ─────────────────────────────── reading ───────────────────────────────
//
// The reader neither unescapes nor escapes. Imported files come from customers' spreadsheets,
// so a leading apostrophe is a character they typed (`'Tis the season`), and a caption such as
// `-40% this week` must publish as written. [`Writer::row`] escapes on the way out.

/// The most fields one record may carry.
///
/// A bound on allocation: without it a file of only commas allocates a `String` per byte.
const MAX_FIELDS: usize = 64;

/// A file that could not be read, and the line to look at.
///
/// The reason is a fixed sentence, never built from the caller's bytes; the line number is the
/// only interpolated value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadError {
    /// The 1-based physical line the offending record began on.
    pub line: usize,
    /// What is wrong with it. A fixed sentence.
    pub reason: &'static str,
}

/// One record, and the line it began on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    /// 1-based, counting physical lines of the file, so it is the number an editor shows. A record
    /// carrying a quoted newline spans several and is reported at the first.
    pub line: usize,
    /// The decoded fields, in order, untrimmed.
    pub fields: Vec<String>,
}

/// Read a whole file into records.
///
/// Lenient where spreadsheets differ: a leading BOM is stripped; `\r\n`, `\n` and a lone `\r` all
/// end a record; whitespace before an opening quote is skipped (unquoted fields keep theirs). A
/// quote inside an unquoted field is literal. Text after a closing quote is refused, because that
/// is what an undoubled inner quote looks like.
///
/// # Errors
///
/// A malformed file, or one holding more than `max_records` records. Both name the line.
pub fn read(text: &str, max_records: usize) -> Result<Vec<Record>, ReadError> {
    /// A quoted field never closed.
    const UNTERMINATED: &str = "a quoted field is never closed before the end of the file";
    /// The shape an undoubled inner quote makes.
    const TEXT_AFTER_QUOTE: &str = "a quoted field has text after its closing quote, which is what \
                                    an inner quote written once instead of twice looks like";
    /// Too many columns to be a file this endpoint reads.
    const TOO_MANY_FIELDS: &str = "a record with more columns than any import file has";

    let body = text.strip_prefix(BOM).unwrap_or(text);
    let mut out: Vec<Record> = Vec::new();
    let mut fields: Vec<String> = Vec::new();
    let mut field = String::new();
    // Whitespace held back while a field is still empty, in case the next character opens a quote.
    let mut pending: String = String::new();
    let mut line = 1_usize;
    let mut record_line = 1_usize;
    let mut in_quotes = false;
    let mut opened_at = 1_usize;
    // This field began with a quote that has since closed. Only a delimiter may follow.
    let mut closed = false;
    // Any character at all in the record in progress. A physical line with none is skipped, so a
    // trailing newline or a blank line is not a row.
    let mut seen = false;
    let mut chars = body.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                    closed = true;
                }
            } else {
                if ch == '\n' {
                    line += 1;
                }
                field.push(ch);
            }
            continue;
        }

        match ch {
            '"' if field.is_empty() && !closed => {
                // Whatever whitespace preceded it was indentation, not content.
                pending.clear();
                in_quotes = true;
                opened_at = line;
                seen = true;
            }
            ',' => {
                if fields.len() >= MAX_FIELDS {
                    return Err(ReadError {
                        line: record_line,
                        reason: TOO_MANY_FIELDS,
                    });
                }
                field.push_str(&pending);
                pending.clear();
                fields.push(std::mem::take(&mut field));
                closed = false;
                seen = true;
            }
            '\r' | '\n' => {
                if ch == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                line += 1;
                if seen {
                    if out.len() >= max_records {
                        return Err(ReadError {
                            line: record_line,
                            reason: TOO_MANY_RECORDS,
                        });
                    }
                    field.push_str(&pending);
                    fields.push(std::mem::take(&mut field));
                    out.push(Record {
                        line: record_line,
                        fields: std::mem::take(&mut fields),
                    });
                }
                pending.clear();
                closed = false;
                seen = false;
                record_line = line;
            }
            // Only a delimiter may follow a closing quote; whitespace between them is tolerated.
            _ if closed && !ch.is_whitespace() => {
                return Err(ReadError {
                    line: record_line,
                    reason: TEXT_AFTER_QUOTE,
                });
            }
            _ if closed => {}
            // Held back so that a following quote opens the field instead of landing inside it.
            ' ' | '\t' if field.is_empty() => pending.push(ch),
            _ => {
                field.push_str(&pending);
                pending.clear();
                field.push(ch);
                seen = true;
            }
        }
    }

    if in_quotes {
        return Err(ReadError {
            line: opened_at,
            reason: UNTERMINATED,
        });
    }
    if seen {
        if out.len() >= max_records {
            return Err(ReadError {
                line: record_line,
                reason: TOO_MANY_RECORDS,
            });
        }
        field.push_str(&pending);
        fields.push(field);
        out.push(Record {
            line: record_line,
            fields,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The inverse of [`escape`], which proves the escape loses nothing.
    ///
    /// Test-only: the import must not unescape (see the reading section header).
    fn unescape(value: &str) -> String {
        value.strip_prefix('\'').unwrap_or(value).to_owned()
    }

    /// Read a whole record back the way RFC 4180 says a consumer must.
    ///
    /// A real parser, so an undoubled inner quote closes the field early and the record comes back
    /// with the wrong number of fields instead of passing silently.
    fn parse_record(record: &str) -> Vec<String> {
        let mut fields = Vec::new();
        let mut field = String::new();
        let mut chars = record.chars().peekable();

        loop {
            assert_eq!(
                chars.next(),
                Some('"'),
                "every field this writer emits is quoted"
            );
            loop {
                let ch = chars.next().expect("a field that closes");
                if ch != '"' {
                    field.push(ch);
                    continue;
                }
                // A quote inside a quoted field is written twice. One quote here means the field
                // ended; two mean a literal quote and the field continues.
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                    continue;
                }
                break;
            }
            fields.push(std::mem::take(&mut field));
            match chars.next() {
                Some(',') => {}
                None => return fields,
                Some(other) => panic!("a field ended and was followed by {other:?}"),
            }
        }
    }

    /// One record's worth of decoded values: parsed, then un-escaped.
    fn decode_record(record: &str) -> Vec<String> {
        parse_record(record).iter().map(|f| unescape(f)).collect()
    }

    // ─────────────────────────── the reader ───────────────────────────

    /// The cap every reader test passes, big enough that nothing but the cap test meets it.
    const MANY: usize = 1_000;

    /// Read a file and unwrap, so a test that is not about failure does not say so twice.
    fn rows(text: &str) -> Vec<Record> {
        read(text, MANY).expect("a file this test wrote is readable")
    }

    #[test]
    fn a_file_this_module_wrote_is_a_file_this_module_reads() {
        // Writer and reader over the same hostile list. What comes back is `escape(original)`,
        // not `original`: the reader must not unescape.
        let originals = [
            "The maths nobody runs, before they run out.",
            "She said \"we tried that\" and left.",
            "line one\nline two",
            "=1+1",
            "=cmd|' /C calc'!A0",
            "-40% this week",
            "'already quoted'",
            "",
            "commas, quotes \" and\nnewlines, together",
            "🎬 launch day 👩‍💻",
            "مرحبا بالعالم",
        ];

        let mut writer = Writer::new();
        writer.row(originals);
        writer.row(["second", "record"]);
        let file = writer.finish();

        let read = rows(&file);
        assert_eq!(read.len(), 2, "{file:?}");
        assert_eq!(
            read[0].fields,
            originals.iter().map(|v| escape(v)).collect::<Vec<_>>(),
            "the writer's file did not come back through the reader"
        );
        assert_eq!(read[1].fields, ["second", "record"]);
        // The first record's captions hold two `\n`, so the second record starts on line 4.
        assert_eq!(read[0].line, 1);
        assert_eq!(read[1].line, 4);
    }

    #[test]
    fn the_reader_neither_escapes_nor_unescapes() {
        // A value that the writer would escape is stored as itself, and a leading apostrophe is
        // kept. An import must not sanitise: `-40% this week` is an ordinary caption.
        let file = "a,b\n-40% this week,'Tis the season\n";
        let read = rows(file);
        assert_eq!(read[1].fields, ["-40% this week", "'Tis the season"]);
    }

    #[test]
    fn the_three_line_endings_all_end_a_record() {
        // Excel writes CRLF, Sheets and Numbers write LF, old Mac tools write CR.
        for (name, file) in [
            ("CRLF", "a,b\r\nc,d\r\n"),
            ("LF", "a,b\nc,d\n"),
            ("CR", "a,b\rc,d\r"),
            ("mixed", "a,b\r\nc,d\n"),
            ("no trailing separator", "a,b\nc,d"),
        ] {
            let read = rows(file);
            assert_eq!(read.len(), 2, "{name}");
            assert_eq!(read[0].fields, ["a", "b"], "{name}");
            assert_eq!(read[1].fields, ["c", "d"], "{name}");
            assert_eq!((read[0].line, read[1].line), (1, 2), "{name}");
        }
    }

    #[test]
    fn a_byte_order_mark_does_not_become_part_of_the_first_column_name() {
        // Without the strip the first header cell is `\u{feff}caption` and reads as unknown.
        let read = rows(&format!(
            "{BOM}caption,videoUrl\nhello,https://example.com/v.mp4\n"
        ));
        assert_eq!(read[0].fields, ["caption", "videoUrl"]);
        // Only one mark is stripped; a second is content.
        let read = rows(&format!("{BOM}{BOM}caption\n"));
        assert_eq!(read[0].fields, [format!("{BOM}caption")]);
    }

    #[test]
    fn a_blank_line_is_not_a_row() {
        // A trailing newline or a blank line between blocks is not a record.
        let read = rows("a\n\nb\n\n\nc\n");
        assert_eq!(
            read.iter()
                .map(|r| (r.line, r.fields.clone()))
                .collect::<Vec<_>>(),
            [
                (1, vec!["a".to_owned()]),
                (3, vec!["b".to_owned()]),
                (6, vec!["c".to_owned()]),
            ]
        );

        // A line of separators is not blank: it is a record of empty fields, so the endpoint can
        // refuse it instead of skipping it.
        let read = rows("a,b\n,\n");
        assert_eq!(read.len(), 2);
        assert_eq!(read[1].fields, ["", ""]);
    }

    #[test]
    fn a_record_carrying_a_newline_is_reported_at_the_line_it_started_on() {
        // The line an editor shows: a caption over three lines is one row, reported at its start.
        let read = rows("caption\n\"one\ntwo\nthree\"\nnext\n");
        assert_eq!(read.len(), 3);
        assert_eq!(read[1].line, 2);
        assert_eq!(read[1].fields, ["one\ntwo\nthree"]);
        assert_eq!(read[2].line, 5);
    }

    #[test]
    fn an_unclosed_quote_names_the_line_it_opened_on() {
        // The line where the unclosed quote began, not the end of the file.
        let error = read("a\nb\n\"never closed\nd\ne\n", MANY).expect_err("unterminated");
        assert_eq!(error.line, 3);
        assert!(error.reason.contains("never closed"), "{error:?}");
    }

    #[test]
    fn an_inner_quote_written_once_is_refused_rather_than_truncating_a_caption() {
        // An undoubled inner quote. A lenient reader would truncate the caption; this one refuses.
        let error = read("caption\n\"She said \"hi\" and left\"\n", MANY).expect_err("refused");
        assert_eq!(error.line, 2);
        assert!(error.reason.contains("closing quote"), "{error:?}");

        // The correctly escaped form of the same caption is accepted.
        let read = rows("caption\n\"She said \"\"hi\"\" and left\"\n");
        assert_eq!(read[1].fields, ["She said \"hi\" and left"]);
    }

    #[test]
    fn a_quote_that_is_not_the_first_character_of_a_field_is_a_literal_quote() {
        // A quote inside an unquoted cell is literal, not an error.
        let read = rows("caption\nShe said \"we tried that\" and left\n");
        assert_eq!(read[1].fields, ["She said \"we tried that\" and left"]);
    }

    #[test]
    fn whitespace_before_an_opening_quote_is_not_part_of_the_value() {
        // Whitespace before an opening quote is skipped, so the quotes do not reach the caption.
        let read = rows("a, \"b\" ,\t\"c\"\n");
        assert_eq!(read[0].fields, ["a", "b", "c"]);

        // Leading whitespace on an unquoted field is kept; trimming is the endpoint's decision.
        let read = rows("a,  b\n");
        assert_eq!(read[0].fields, ["a", "  b"]);
    }

    #[test]
    fn a_file_with_more_records_than_the_cap_is_refused_rather_than_truncated() {
        // Too many rows is a refusal, never a file silently truncated.
        let file = "a\nb\nc\nd\n";
        assert_eq!(rows(file).len(), 4);
        let error = read(file, 3).expect_err("over the cap");
        assert!(error.reason.contains("more rows"), "{error:?}");
        // Exactly at the cap is fine.
        assert_eq!(read(file, 4).expect("at the cap").len(), 4);
    }

    #[test]
    fn a_record_with_absurdly_many_columns_is_refused_before_it_is_allocated() {
        // A file of only commas is legal CSV and one record; the field cap refuses it early.
        let file = ",".repeat(MAX_FIELDS + 4);
        let error = read(&file, MANY).expect_err("too many columns");
        assert!(error.reason.contains("more columns"), "{error:?}");
        // The boundary, from below: a record of exactly MAX_FIELDS fields reads.
        let ok = ",".repeat(MAX_FIELDS - 1);
        assert_eq!(
            read(&ok, MANY).expect("at the cap")[0].fields.len(),
            MAX_FIELDS
        );
    }

    #[test]
    fn an_empty_file_is_no_records_rather_than_one_empty_one() {
        for file in ["", "\n", "\r\n", BOM, &format!("{BOM}\r\n")] {
            assert!(read(file, MANY).expect("empty").is_empty(), "{file:?}");
        }
    }

    #[test]
    fn every_hostile_caption_round_trips_and_none_of_them_executes() {
        // Separator shapes, formula shapes, apostrophe shapes, and three values that must come
        // back untouched. Both directions are checked: nothing executes, and the round trip is
        // exact.
        let originals = [
            "The maths nobody runs, before they run out.",
            "She said \"we tried that\" and left.",
            "line one\nline two",
            "=1+1",
            "=HYPERLINK(\"https://evil.example\",\"click\")",
            // The DDE form: it starts another program, so it is remote code execution.
            "=cmd|' /C calc'!A0",
            "+41 22 555 0100",
            "-40% this week",
            "@everyone",
            "\t=1+1",
            "\r=1+1",
            "'already quoted'",
            "''double apostrophe",
            "",
            "ordinary",
            "commas, quotes \" and\nnewlines, together",
            // Not attacks; the escape must leave them alone. A NUL: not a trigger, must survive.
            "before\u{0}after",
            // An emoji ZWJ sequence: must not come back split.
            "🎬 launch day 👩‍💻",
            // Right-to-left text, then a leading RTL override. The override only changes display,
            // so it is not a trigger.
            "مرحبا بالعالم",
            "\u{202e}reversed",
        ];

        let mut writer = Writer::new();
        writer.row(originals);
        let file = writer.finish();
        let record = file
            .trim_start_matches(BOM)
            .strip_suffix(RECORD_SEPARATOR)
            .expect("the record ends with CRLF");

        assert_eq!(
            decode_record(record),
            originals,
            "the record did not round-trip"
        );

        // What a spreadsheet sees after the CSV parser consumes the quotes: never a formula.
        for (original, seen) in originals.iter().zip(parse_record(record)) {
            assert!(
                !seen.starts_with(['=', '+', '-', '@', '\t', '\r']),
                "{original:?} reaches a cell as {seen:?}"
            );
        }
    }

    #[test]
    fn a_separator_inside_a_caption_cannot_split_a_record() {
        // A consumer that splits on `\r\n` without tracking quotes still gets the right records.
        let mut writer = Writer::new();
        writer.row(["a,b", "c\nd"]);
        writer.row(["e", "f"]);
        let file = writer.finish();

        let records: Vec<&str> = file
            .trim_start_matches(BOM)
            .split(RECORD_SEPARATOR)
            .filter(|part| !part.is_empty())
            .collect();
        assert_eq!(records.len(), 2, "{file:?}");
        assert_eq!(records[0], "\"a,b\",\"c\nd\"");
        assert_eq!(records[1], "\"e\",\"f\"");
    }

    #[test]
    fn the_file_opens_as_utf_eight_in_excel() {
        // Without the BOM, non-ASCII captions are mojibake in Excel.
        let mut writer = Writer::new();
        writer.row(["Grüße", "スープ"]);
        let file = writer.finish();
        assert!(file.starts_with(BOM));
        assert_eq!(file.matches(BOM).count(), 1, "one mark, not one per row");
        assert!(file.contains("Grüße") && file.contains("スープ"));
    }

    #[test]
    fn every_field_is_quoted_even_when_it_did_not_have_to_be() {
        // One shape for the whole file: every field quoted.
        assert_eq!(field("plain"), "\"plain\"");
        assert_eq!(field("4820"), "\"4820\"");
        assert_eq!(field(""), "\"\"");
    }

    #[test]
    fn the_escape_is_the_identity_on_anything_that_is_not_dangerous() {
        // Otherwise every caption would carry a leading apostrophe.
        //
        // The last four guard against widening `FORMULA_TRIGGERS`, which the round-trip test
        // cannot detect because `unescape` strips whatever `escape` added.
        for safe in [
            "ordinary",
            "4820",
            " leading space",
            "a=b",
            "x'y",
            "before\u{0}after",
            "🎬 launch day 👩‍💻",
            "مرحبا بالعالم",
            "\u{202e}reversed",
        ] {
            assert_eq!(
                escape(safe),
                safe,
                "{safe:?} was escaped and need not have been"
            );
        }
    }
}
