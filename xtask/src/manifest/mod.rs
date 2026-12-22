//! A line-oriented reader for the manifests this repository writes: table headers and
//! `key = value` lines, where a value continues over the following lines while a bracket or
//! brace is open. It reads what the policy checks need and is not a general TOML parser;
//! anything it cannot read is reported, never guessed: a string over several lines, whose
//! lines would pass for entries, and a quoted key or a string with an escape [`string`] does
//! not decode, which would not pass for the key or the text it is.

/// One `key = value` line. `value` is the raw text after `=`, comments removed and
/// continuation lines joined with a space.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// 1-based line of the key.
    pub line: usize,
    pub key: String,
    pub value: String,
}

/// A `[name]` table, or one element of a `[[name]]` array of tables.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    pub line: usize,
    pub name: String,
    pub array: bool,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Manifest {
    /// Entries written before the first table header.
    pub top: Vec<Entry>,
    pub tables: Vec<Table>,
    /// Lines that are neither blank, a header nor an entry, that open a string over several
    /// lines, or that hold a quoted key, in an inline table too, or an undecoded escape.
    pub unreadable: Vec<usize>,
}

impl Manifest {
    pub fn parse(text: &str) -> Self {
        let mut manifest = Self::default();
        let mut open: Option<(Entry, i32)> = None;
        for (index, raw) in text.lines().enumerate() {
            let number = index + 1;
            let line = strip_comment(raw).trim();
            let over_lines = line.contains("\"\"\"") || line.contains("'''");
            if over_lines || has_quoted_key(line) || has_undecoded_escape(line) {
                manifest.unreadable.push(number);
            }
            if let Some((mut entry, depth)) = open.take() {
                entry.value.push(' ');
                entry.value.push_str(line);
                let depth = depth + bracket_balance(line);
                if depth > 0 {
                    open = Some((entry, depth));
                } else {
                    manifest.push(entry);
                }
                continue;
            }
            if line.is_empty() {
                continue;
            }
            if let Some((name, array)) = header(line) {
                manifest.tables.push(Table {
                    line: number,
                    name,
                    array,
                    entries: Vec::new(),
                });
            } else if let Some((key, value)) = split_entry(line) {
                let entry = Entry {
                    line: number,
                    key: key.to_owned(),
                    value: value.to_owned(),
                };
                let depth = bracket_balance(value);
                if depth > 0 {
                    open = Some((entry, depth));
                } else {
                    manifest.push(entry);
                }
            } else {
                manifest.unreadable.push(number);
            }
        }
        if let Some((entry, _)) = open {
            manifest.unreadable.push(entry.line);
        }
        manifest
    }

    fn push(&mut self, entry: Entry) {
        match self.tables.last_mut() {
            Some(table) => table.entries.push(entry),
            None => self.top.push(entry),
        }
    }

    /// The first plain table named `name`.
    pub fn table(&self, name: &str) -> Option<&Table> {
        self.tables
            .iter()
            .find(|table| !table.array && table.name == name)
    }
}

impl Table {
    /// The raw value of `key` in this table.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|entry| entry.key == key)
            .map(|entry| entry.value.as_str())
    }
}

/// `line` without a trailing `#` comment; a `#` inside a string is kept.
pub fn strip_comment(line: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (index, character) in line.char_indices() {
        match quote {
            Some('"') if escaped => escaped = false,
            Some('"') if character == '\\' => escaped = true,
            Some(open) if character == open => quote = None,
            Some(_) => {}
            None if character == '"' || character == '\'' => quote = Some(character),
            None if character == '#' => return &line[..index],
            None => {}
        }
    }
    line
}

/// Whether a key of `line`, its own or one of an inline table, is quoted.
fn has_quoted_key(line: &str) -> bool {
    let mut start = 0;
    let mut quoted = false;
    scan_outside_strings(line, |index, character| match character {
        '[' | '{' | ',' => start = index + 1,
        '=' => {
            quoted |= line[start..index].contains(['"', '\'']);
            start = index + 1;
        }
        _ => {}
    });
    quoted
}

/// Whether a basic string of `line` holds an escape other than the two [`string`] decodes.
fn has_undecoded_escape(line: &str) -> bool {
    let mut quote: Option<char> = None;
    let mut characters = line.chars();
    while let Some(character) = characters.next() {
        match quote {
            Some('"') if character == '\\' => {
                if !matches!(characters.next(), Some('"' | '\\')) {
                    return true;
                }
            }
            Some(open) if character == open => quote = None,
            Some(_) => {}
            None if character == '"' || character == '\'' => quote = Some(character),
            None => {}
        }
    }
    false
}

/// Opened minus closed brackets and braces outside strings.
fn bracket_balance(text: &str) -> i32 {
    let mut balance = 0;
    scan_outside_strings(text, |_, character| match character {
        '[' | '{' => balance += 1,
        ']' | '}' => balance -= 1,
        _ => {}
    });
    balance
}

/// Calls `visit` with every character of `text` that is outside a string, and its index.
fn scan_outside_strings(text: &str, mut visit: impl FnMut(usize, char)) {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (index, character) in text.char_indices() {
        match quote {
            Some('"') if escaped => escaped = false,
            Some('"') if character == '\\' => escaped = true,
            Some(open) if character == open => quote = None,
            Some(_) => {}
            None if character == '"' || character == '\'' => quote = Some(character),
            None => visit(index, character),
        }
    }
}

/// `[name]` or `[[name]]`, with the name trimmed.
fn header(line: &str) -> Option<(String, bool)> {
    if let Some(inner) = line
        .strip_prefix("[[")
        .and_then(|rest| rest.strip_suffix("]]"))
    {
        return Some((inner.trim().to_owned(), true));
    }
    let inner = line.strip_prefix('[')?.strip_suffix(']')?;
    Some((inner.trim().to_owned(), false))
}

/// `key = value` split at the first `=` outside a quoted key.
fn split_entry(line: &str) -> Option<(&str, &str)> {
    let mut split = None;
    scan_outside_strings(line, |index, character| {
        if character == '=' && split.is_none() {
            split = Some(index);
        }
    });
    let index = split?;
    let key = line[..index].trim();
    let value = line[index + 1..].trim();
    (!key.is_empty() && !value.is_empty()).then_some((key, value))
}

/// The text of a whole-value string: `"basic"` (with `\"` and `\\`) or `'literal'`. Any other
/// escape (`\u002E`, `\n`, ...) makes it `None`: a value whose text cargo would decode
/// differently is never read as something else.
pub fn string(value: &str) -> Option<String> {
    let value = value.trim();
    if let Some(inner) = value
        .strip_prefix('\'')
        .and_then(|rest| rest.strip_suffix('\''))
    {
        return (!inner.contains('\'')).then(|| inner.to_owned());
    }
    let inner = value.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::with_capacity(inner.len());
    let mut characters = inner.chars();
    while let Some(character) = characters.next() {
        match character {
            '\\' => match characters.next()? {
                escaped @ ('"' | '\\') => out.push(escaped),
                _ => return None,
            },
            '"' => return None,
            other => out.push(other),
        }
    }
    Some(out)
}

/// The `key = value` pairs of an inline table `{ ... }`, values raw.
pub fn inline_table(value: &str) -> Option<Vec<(String, String)>> {
    let inner = value.trim().strip_prefix('{')?.strip_suffix('}')?;
    let mut pairs = Vec::new();
    for part in split_top_level(inner) {
        if part.trim().is_empty() {
            continue;
        }
        let (key, value) = split_entry(part.trim())?;
        pairs.push((key.to_owned(), value.to_owned()));
    }
    Some(pairs)
}

/// The strings of an array value `[ "a", "b" ]`.
pub fn string_array(value: &str) -> Option<Vec<String>> {
    let inner = value.trim().strip_prefix('[')?.strip_suffix(']')?;
    split_top_level(inner)
        .into_iter()
        .filter(|part| !part.trim().is_empty())
        .map(string)
        .collect()
}

/// `text` split at the commas outside strings, brackets and braces.
fn split_top_level(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0;
    let mut start = 0;
    scan_outside_strings(text, |index, character| match character {
        '[' | '{' => depth += 1,
        ']' | '}' => depth -= 1,
        ',' if depth == 0 => {
            parts.push(&text[start..index]);
            start = index + 1;
        }
        _ => {}
    });
    parts.push(&text[start..]);
    parts
}

#[cfg(test)]
mod tests;
