//! Python's `csv.reader` and `csv.DictReader` with the default (`excel`) dialect, ported
//! from `CPython` 3.13's `_csv.c` so that every file splits into the same rows and fields:
//! quotes only at the start of a field, a quote inside a quoted field doubled, text after a
//! closing quote kept, a line break inside quotes kept, and the same errors.

use std::collections::HashMap;

use indexmap::IndexMap;

/// Python's `csv.field_size_limit()` default.
const FIELD_LIMIT: usize = 131_072;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    StartRecord,
    StartField,
    InField,
    InQuotedField,
    QuoteInQuotedField,
    EatCrnl,
}

/// One character of a line, or the end of the line (`EOL` in `_csv.c`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Input {
    Char(char),
    Eol,
}

/// Python's `csv.reader(io.StringIO(text))`: rows of fields, or the error that stopped it.
/// After an error it yields nothing more, as the loop that met the exception stops.
#[derive(Debug)]
pub(crate) struct Reader<'a> {
    rest: &'a str,
    state: State,
    fields: Vec<String>,
    field: String,
    /// Characters in `field`.
    field_len: usize,
    stopped: bool,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(text: &'a str) -> Reader<'a> {
        Reader {
            rest: text,
            state: State::StartRecord,
            fields: Vec::new(),
            field: String::new(),
            field_len: 0,
            stopped: false,
        }
    }

    fn save_field(&mut self) {
        self.fields.push(std::mem::take(&mut self.field));
        self.field_len = 0;
    }

    fn add_char(&mut self, c: char) -> Result<(), String> {
        if self.field_len >= FIELD_LIMIT {
            return Err(format!("field larger than field limit ({FIELD_LIMIT})"));
        }
        self.field.push(c);
        self.field_len += 1;
        Ok(())
    }

    fn end_field(&mut self, c: Input) {
        self.save_field();
        self.state = if c == Input::Eol {
            State::StartRecord
        } else {
            State::EatCrnl
        };
    }

    fn process(&mut self, c: Input) -> Result<(), String> {
        let newline = matches!(c, Input::Char('\n' | '\r'));
        match self.state {
            State::StartRecord => {
                if c == Input::Eol {
                    return Ok(());
                }
                if newline {
                    self.state = State::EatCrnl;
                    return Ok(());
                }
                self.state = State::StartField;
                self.process(c)
            }
            State::StartField => match c {
                Input::Eol => {
                    self.end_field(c);
                    Ok(())
                }
                _ if newline => {
                    self.end_field(c);
                    Ok(())
                }
                Input::Char('"') => {
                    self.state = State::InQuotedField;
                    Ok(())
                }
                Input::Char(',') => {
                    self.save_field();
                    Ok(())
                }
                Input::Char(ch) => {
                    self.add_char(ch)?;
                    self.state = State::InField;
                    Ok(())
                }
            },
            State::InField => match c {
                Input::Eol => {
                    self.end_field(c);
                    Ok(())
                }
                _ if newline => {
                    self.end_field(c);
                    Ok(())
                }
                Input::Char(',') => {
                    self.save_field();
                    self.state = State::StartField;
                    Ok(())
                }
                Input::Char(ch) => self.add_char(ch),
            },
            State::InQuotedField => match c {
                Input::Eol => Ok(()),
                Input::Char('"') => {
                    self.state = State::QuoteInQuotedField;
                    Ok(())
                }
                Input::Char(ch) => self.add_char(ch),
            },
            State::QuoteInQuotedField => match c {
                Input::Char('"') => {
                    self.add_char('"')?;
                    self.state = State::InQuotedField;
                    Ok(())
                }
                Input::Char(',') => {
                    self.save_field();
                    self.state = State::StartField;
                    Ok(())
                }
                Input::Eol => {
                    self.end_field(c);
                    Ok(())
                }
                _ if newline => {
                    self.end_field(c);
                    Ok(())
                }
                Input::Char(ch) => {
                    self.add_char(ch)?;
                    self.state = State::InField;
                    Ok(())
                }
            },
            State::EatCrnl => match c {
                _ if newline => Ok(()),
                Input::Eol => {
                    self.state = State::StartRecord;
                    Ok(())
                }
                Input::Char(_) => Err(
                    "new-line character seen in unquoted field - do you need to open the file with newline=''?"
                        .into(),
                ),
            },
        }
    }

    fn next_row(&mut self) -> Option<Result<Vec<String>, String>> {
        self.state = State::StartRecord;
        self.fields.clear();
        self.field.clear();
        self.field_len = 0;
        loop {
            if self.rest.is_empty() {
                // The end of the text: a field still open is the last of its row.
                if !self.field.is_empty() || self.state == State::InQuotedField {
                    self.save_field();
                    return Some(Ok(std::mem::take(&mut self.fields)));
                }
                return None;
            }
            // `io.StringIO` gives lines ending at `\n` only.
            let end = self.rest.find('\n').map_or(self.rest.len(), |n| n + 1);
            let (line, rest) = self.rest.split_at(end);
            self.rest = rest;
            for c in line.chars() {
                if let Err(e) = self.process(Input::Char(c)) {
                    return Some(Err(e));
                }
            }
            if let Err(e) = self.process(Input::Eol) {
                return Some(Err(e));
            }
            if self.state == State::StartRecord {
                return Some(Ok(std::mem::take(&mut self.fields)));
            }
        }
    }
}

impl Iterator for Reader<'_> {
    type Item = Result<Vec<String>, String>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.stopped {
            return None;
        }
        let row = self.next_row();
        if matches!(row, None | Some(Err(_))) {
            self.stopped = true;
        }
        row
    }
}

/// One row of [`DictReader`]: Python's dict of header to value. A value is `None` where the
/// row is shorter than the header (`restval`); fields beyond the header go under the key
/// `None` (`restkey`), kept here as `rest`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DictRow {
    pub(crate) values: IndexMap<String, Option<String>>,
    pub(crate) rest: Option<Vec<String>>,
}

impl DictRow {
    /// `row.get(key)`: `None` for a key not there or a missing value.
    pub(crate) fn get(&self, key: &str) -> Option<&str> {
        self.values.get(key).and_then(Option::as_deref)
    }

    /// `(row.get(key) or "")`.
    pub(crate) fn text(&self, key: &str) -> &str {
        self.get(key).unwrap_or("")
    }
}

/// Python's `csv.DictReader(io.StringIO(text))`. The first row is the header, read when
/// [`DictReader::fieldnames`] is first asked for, as Python reads it.
#[derive(Debug)]
pub(crate) struct DictReader<'a> {
    reader: Reader<'a>,
    fieldnames: Header,
    /// Each header name's last place, so that a short row sets `restval` only where it
    /// overwrites a value (a name that comes twice), in time linear in the row.
    last: HashMap<String, usize>,
}

/// The header row: not read yet, or read (`None` for an empty text).
#[derive(Debug)]
enum Header {
    Unread,
    Read(Option<Vec<String>>),
}

impl<'a> DictReader<'a> {
    pub(crate) fn new(text: &'a str) -> DictReader<'a> {
        DictReader {
            reader: Reader::new(text),
            fieldnames: Header::Unread,
            last: HashMap::new(),
        }
    }

    /// The header: `None` for an empty text.
    ///
    /// # Errors
    /// The `csv.Error` met reading it.
    pub(crate) fn fieldnames(&mut self) -> Result<Option<&[String]>, String> {
        if matches!(self.fieldnames, Header::Unread) {
            let first = self.reader.next().transpose()?;
            self.fieldnames = Header::Read(first);
            self.index();
        }
        Ok(self.names())
    }

    fn names(&self) -> Option<&[String]> {
        match &self.fieldnames {
            Header::Read(names) => names.as_deref(),
            Header::Unread => None,
        }
    }

    /// Replaces the header, as assigning `reader.fieldnames` does.
    pub(crate) fn set_fieldnames(&mut self, names: Vec<String>) {
        self.fieldnames = Header::Read(Some(names));
        self.index();
    }

    fn index(&mut self) {
        let last = self.names().map_or_else(HashMap::new, |names| {
            names
                .iter()
                .enumerate()
                .map(|(i, name)| (name.clone(), i))
                .collect()
        });
        self.last = last;
    }
}

impl Iterator for DictReader<'_> {
    type Item = Result<DictRow, String>;

    fn next(&mut self) -> Option<Self::Item> {
        if let Err(e) = self.fieldnames() {
            return Some(Err(e));
        }
        let row = loop {
            match self.reader.next()? {
                Ok(row) if row.is_empty() => {}
                other => break other,
            }
        };
        let mut row = match row {
            Ok(row) => row,
            Err(e) => return Some(Err(e)),
        };
        // A text that is empty past the header has no header to zip with: Python's
        // `zip(None, row)` fails; no row reaches here then, as the reader is done.
        let names: &[String] = self.names().unwrap_or(&[]);
        let mut out = DictRow::default();
        if names.len() < row.len() {
            out.rest = Some(row.split_off(names.len()));
        }
        // Python then sets `restval` (None) for each name past the row's end; a name not
        // already set reads as missing anyway, so only one met earlier in the row is reset.
        let width = row.len();
        for (name, value) in names.iter().zip(row) {
            let reset = self.last.get(name).is_some_and(|&at| at >= width);
            out.values.insert(name.clone(), (!reset).then_some(value));
        }
        Some(Ok(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Seen<'a> = (Option<&'a str>, Option<&'a str>, Option<Vec<String>>);

    #[test]
    fn short_rows_and_repeated_names_as_python() {
        // `list(csv.DictReader(io.StringIO("a,b,a\n1\n1,2\n1,2,3,4\n")))` in Python 3.13:
        // {'a': None, 'b': None}, {'a': None, 'b': '2'},
        // {'a': '3', 'b': '2', None: ['4']}.
        let rows: Vec<DictRow> = DictReader::new("a,b,a\n1\n1,2\n1,2,3,4\n")
            .map(|r| r.expect("csv"))
            .collect();
        let got: Vec<Seen> = rows
            .iter()
            .map(|r| (r.get("a"), r.get("b"), r.rest.clone()))
            .collect();
        assert_eq!(
            got,
            [
                (None, None, None),
                (None, Some("2"), None),
                (Some("3"), Some("2"), Some(vec!["4".to_owned()])),
            ]
        );
    }
}
