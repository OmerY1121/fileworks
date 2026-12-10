use super::{CompareContext, CompareError, CompareMode, CompareResult, FileSnapshot};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Read};
use std::path::Path;

const MAX_BYTES: u64 = 4 * 1024 * 1024;
const MAX_DEPTH: usize = 64;
const MAX_COLUMNS: usize = 256;
const MAX_OUTPUT_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum StructuredChange {
    Added,
    Removed,
    Modified,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct JsonDifference {
    /// RFC 6901 JSON Pointer; empty string denotes the root.
    pub pointer: String,
    pub change: StructuredChange,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct JsonComparison {
    pub differences: Vec<JsonDifference>,
}
impl JsonComparison {
    pub fn equivalent(&self) -> bool {
        self.differences.is_empty()
    }
}

fn inputs(
    left: &Path,
    right: &Path,
    ctx: &mut CompareContext,
) -> CompareResult<(FileSnapshot, FileSnapshot, String, String)> {
    ctx.check_cancelled()?;
    if ctx.options().mode != CompareMode::Content {
        return Err(CompareError::InvalidInput(
            "Structured comparison requires content mode",
        ));
    }
    let a = FileSnapshot::capture(left, ctx)?;
    let b = FileSnapshot::capture(right, ctx)?;
    if a.bytes() > MAX_BYTES || b.bytes() > MAX_BYTES {
        return Err(CompareError::LimitExceeded(
            "Structured input size limit exceeded",
        ));
    }
    ctx.require_read_budget(a.bytes() + b.bytes())?;
    let x = read_utf8(&a, ctx)?;
    let y = read_utf8(&b, ctx)?;
    Ok((a, b, x, y))
}

fn read_utf8(snapshot: &FileSnapshot, ctx: &mut CompareContext) -> CompareResult<String> {
    let (mut file, metadata) = snapshot.open_for_comparison()?;
    let mut bytes = vec![0; snapshot.bytes() as usize];
    let mut offset = 0;
    while offset < bytes.len() {
        ctx.check_cancelled()?;
        let end = (offset + 64 * 1024).min(bytes.len());
        match file.read(&mut bytes[offset..end]) {
            Ok(0) => return Err(CompareError::SnapshotChanged),
            Ok(n) => {
                ctx.account_read(n as u64)?;
                offset += n;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        }
    }
    snapshot.verify_handle(&file, &metadata)?;
    let mut text = String::from_utf8(bytes)
        .map_err(|_| CompareError::InvalidInput("Invalid structured UTF-8"))?;
    if text.starts_with('\u{feff}') {
        drop(text.drain(..3));
    }
    Ok(text)
}

// Keep number lexemes rather than rounding through f64. String tokens use serde_json's decoder.
#[derive(Debug)]
enum Json<'a> {
    Null,
    Bool(bool),
    Number(&'a str),
    String(String),
    Array(Vec<Json<'a>>),
    Object(BTreeMap<String, Json<'a>>),
}
struct Parser<'a, 'b> {
    text: &'a str,
    pos: usize,
    ctx: &'b mut CompareContext,
}
fn invalid_json() -> CompareError {
    CompareError::InvalidInput("Invalid JSON")
}
impl<'a, 'b> Parser<'a, 'b> {
    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.pos).copied()
    }
    fn ws(&mut self) -> CompareResult<()> {
        while matches!(self.peek(), Some(b' ' | b'\r' | b'\n' | b'\t')) {
            self.pos += 1;
            if self.pos.is_multiple_of(4096) {
                self.ctx.check_cancelled()?;
            }
        }
        Ok(())
    }
    fn take(&mut self, byte: u8) -> bool {
        if self.peek() == Some(byte) {
            self.pos += 1;
            true
        } else {
            false
        }
    }
    fn expect(&mut self, byte: u8) -> CompareResult<()> {
        if self.take(byte) {
            Ok(())
        } else {
            Err(invalid_json())
        }
    }
    fn literal(&mut self, value: &str) -> CompareResult<()> {
        if self.text.as_bytes()[self.pos..].starts_with(value.as_bytes()) {
            self.pos += value.len();
            Ok(())
        } else {
            Err(invalid_json())
        }
    }
    fn string(&mut self) -> CompareResult<String> {
        let start = self.pos;
        self.expect(b'"')?;
        while let Some(byte) = self.peek() {
            self.pos += 1;
            if self.pos % 4096 < 2 {
                self.ctx.check_cancelled()?;
            }
            if byte == b'\\' {
                if self.peek().is_none() {
                    return Err(invalid_json());
                }
                self.pos += 1;
            } else if byte == b'"' {
                return serde_json::from_str(&self.text[start..self.pos])
                    .map_err(|_| invalid_json());
            }
        }
        Err(invalid_json())
    }
    fn digits(&mut self) -> CompareResult<()> {
        let start = self.pos;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.pos += 1;
            if self.pos.is_multiple_of(4096) {
                self.ctx.check_cancelled()?;
            }
        }
        if start == self.pos {
            Err(invalid_json())
        } else {
            Ok(())
        }
    }
    fn number(&mut self) -> CompareResult<&'a str> {
        let start = self.pos;
        self.take(b'-');
        if !self.take(b'0') {
            self.digits()?;
        }
        if self.take(b'.') {
            self.digits()?;
        }
        if self.take(b'e') || self.take(b'E') {
            if !self.take(b'+') {
                self.take(b'-');
            }
            self.digits()?;
        }
        Ok(&self.text[start..self.pos])
    }
    fn value(&mut self, depth: usize) -> CompareResult<Json<'a>> {
        if depth > MAX_DEPTH {
            return Err(CompareError::LimitExceeded("JSON nesting limit exceeded"));
        }
        self.ctx.record_entry()?;
        self.ws()?;
        Ok(match self.peek() {
            Some(b'n') => {
                self.literal("null")?;
                Json::Null
            }
            Some(b't') => {
                self.literal("true")?;
                Json::Bool(true)
            }
            Some(b'f') => {
                self.literal("false")?;
                Json::Bool(false)
            }
            Some(b'"') => Json::String(self.string()?),
            Some(b'-' | b'0'..=b'9') => Json::Number(self.number()?),
            Some(b'[') => {
                self.pos += 1;
                self.ws()?;
                let mut array = Vec::new();
                if !self.take(b']') {
                    loop {
                        array.push(self.value(depth + 1)?);
                        self.ws()?;
                        if self.take(b']') {
                            break;
                        }
                        self.expect(b',')?;
                    }
                }
                Json::Array(array)
            }
            Some(b'{') => {
                self.pos += 1;
                self.ws()?;
                let mut object = BTreeMap::new();
                if !self.take(b'}') {
                    loop {
                        self.ws()?;
                        let key = self.string()?;
                        self.ws()?;
                        self.expect(b':')?;
                        if object.contains_key(&key) {
                            return Err(CompareError::InvalidInput("Duplicate JSON object key"));
                        }
                        object.insert(key, self.value(depth + 1)?);
                        self.ws()?;
                        if self.take(b'}') {
                            break;
                        }
                        self.expect(b',')?;
                    }
                }
                Json::Object(object)
            }
            _ => return Err(invalid_json()),
        })
    }
    fn parse(mut self) -> CompareResult<Json<'a>> {
        let value = self.value(0)?;
        self.ws()?;
        if self.pos != self.text.len() {
            return Err(invalid_json());
        }
        Ok(value)
    }
}

fn output_budget(budget: &mut usize, bytes: usize) -> CompareResult<()> {
    *budget = budget
        .checked_sub(bytes)
        .ok_or(CompareError::LimitExceeded(
            "Structured output limit exceeded",
        ))?;
    Ok(())
}
fn json_diff(
    a: Option<&Json<'_>>,
    b: Option<&Json<'_>>,
    pointer: &mut String,
    out: &mut Vec<JsonDifference>,
    budget: &mut usize,
    ctx: &mut CompareContext,
) -> CompareResult<()> {
    ctx.check_cancelled()?;
    let change = match (a, b) {
        (Some(Json::Object(a)), Some(Json::Object(b))) => {
            for (key, x) in a {
                let old = pointer.len();
                push_pointer(pointer, key);
                json_diff(Some(x), b.get(key), pointer, out, budget, ctx)?;
                pointer.truncate(old);
            }
            for (key, y) in b {
                if !a.contains_key(key) {
                    let old = pointer.len();
                    push_pointer(pointer, key);
                    json_diff(None, Some(y), pointer, out, budget, ctx)?;
                    pointer.truncate(old);
                }
            }
            return Ok(());
        }
        (Some(Json::Array(a)), Some(Json::Array(b))) => {
            for i in 0..a.len().max(b.len()) {
                let old = pointer.len();
                push_pointer(pointer, &i.to_string());
                json_diff(a.get(i), b.get(i), pointer, out, budget, ctx)?;
                pointer.truncate(old);
            }
            return Ok(());
        }
        (Some(Json::Null), Some(Json::Null)) | (None, None) => return Ok(()),
        (Some(Json::Bool(a)), Some(Json::Bool(b))) if a == b => return Ok(()),
        (Some(Json::Number(a)), Some(Json::Number(b))) if a == b => return Ok(()),
        (Some(Json::String(a)), Some(Json::String(b))) if a == b => return Ok(()),
        (None, Some(_)) => StructuredChange::Added,
        (Some(_), None) => StructuredChange::Removed,
        _ => StructuredChange::Modified,
    };
    ctx.record_difference()?;
    output_budget(budget, pointer.len())?;
    out.push(JsonDifference {
        pointer: pointer.clone(),
        change,
    });
    Ok(())
}
fn push_pointer(pointer: &mut String, key: &str) {
    pointer.push('/');
    for ch in key.chars() {
        match ch {
            '~' => pointer.push_str("~0"),
            '/' => pointer.push_str("~1"),
            _ => pointer.push(ch),
        }
    }
}

/// Object order and formatting are ignored; arrays are positional. Numeric spellings are exact
/// (e.g. 1 and 1.0 differ) to avoid false equality due to floating-point rounding.
pub fn compare_json_files(
    left: impl AsRef<Path>,
    right: impl AsRef<Path>,
    ctx: &mut CompareContext,
) -> CompareResult<JsonComparison> {
    let (a, b, x, y) = inputs(left.as_ref(), right.as_ref(), ctx)?;
    let x = Parser {
        text: &x,
        pos: 0,
        ctx,
    }
    .parse()?;
    let y = Parser {
        text: &y,
        pos: 0,
        ctx,
    }
    .parse()?;
    let mut differences = Vec::new();
    let mut budget = MAX_OUTPUT_BYTES;
    json_diff(
        Some(&x),
        Some(&y),
        &mut String::new(),
        &mut differences,
        &mut budget,
        ctx,
    )?;
    a.verify(ctx)?;
    b.verify(ctx)?;
    Ok(JsonComparison { differences })
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CsvCompareOptions {
    /// Empty: positional data rows. Nonempty: exact, unique composite key, by header name.
    pub key_columns: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub enum CsvRowId {
    Position(usize),
    Key(Vec<String>),
}
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct CsvRowDifference {
    pub row: CsvRowId,
    pub change: StructuredChange,
    /// For modified rows, changed common columns in sorted order.
    pub columns: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct CsvComparison {
    pub added_columns: Vec<String>,
    pub removed_columns: Vec<String>,
    pub rows: Vec<CsvRowDifference>,
}
impl CsvComparison {
    pub fn equivalent(&self) -> bool {
        self.added_columns.is_empty() && self.removed_columns.is_empty() && self.rows.is_empty()
    }
}

struct Csv {
    header: BTreeMap<String, usize>,
    rows: Vec<Vec<String>>,
}
fn invalid_csv() -> CompareError {
    CompareError::InvalidInput("Invalid CSV")
}
fn parse_csv(text: &str, ctx: &mut CompareContext) -> CompareResult<Csv> {
    let bytes = text.as_bytes();
    let mut pos = 0;
    let mut rows = Vec::new();
    let mut width = None;
    while pos < bytes.len() {
        let mut row = Vec::new();
        loop {
            ctx.record_entry()?;
            if row.len() == MAX_COLUMNS {
                return Err(CompareError::LimitExceeded("CSV column limit exceeded"));
            }
            let mut field = Vec::new();
            if bytes.get(pos) == Some(&b'"') {
                pos += 1;
                loop {
                    if pos % 4096 < 2 {
                        ctx.check_cancelled()?;
                    }
                    match bytes.get(pos).copied() {
                        Some(b'"') => {
                            pos += 1;
                            if bytes.get(pos) == Some(&b'"') {
                                field.push(b'"');
                                pos += 1;
                            } else {
                                break;
                            }
                        }
                        Some(0) | None => return Err(invalid_csv()),
                        Some(byte) => {
                            field.push(byte);
                            pos += 1;
                        }
                    }
                }
            } else {
                let start = pos;
                while let Some(byte) = bytes.get(pos).copied() {
                    if matches!(byte, b',' | b'\r' | b'\n') {
                        break;
                    }
                    if matches!(byte, b'"' | 0) {
                        return Err(invalid_csv());
                    }
                    pos += 1;
                    if pos % 4096 == 0 {
                        ctx.check_cancelled()?;
                    }
                }
                field.extend_from_slice(&bytes[start..pos]);
            }
            row.push(String::from_utf8(field).map_err(|_| invalid_csv())?);
            match bytes.get(pos).copied() {
                Some(b',') => {
                    pos += 1;
                }
                Some(b'\r') => {
                    pos += 1;
                    if bytes.get(pos) == Some(&b'\n') {
                        pos += 1;
                    }
                    break;
                }
                Some(b'\n') => {
                    pos += 1;
                    break;
                }
                None => break,
                _ => return Err(invalid_csv()),
            }
        }
        match width {
            Some(n) if n != row.len() => {
                return Err(CompareError::InvalidInput("Inconsistent CSV row width"));
            }
            None => width = Some(row.len()),
            _ => {}
        }
        rows.push(row);
    }
    if rows.is_empty() {
        return Err(CompareError::InvalidInput("CSV header required"));
    }
    let mut rows = rows.into_iter();
    let mut header = BTreeMap::new();
    for (i, name) in rows.next().ok_or_else(invalid_csv)?.into_iter().enumerate() {
        if name.is_empty() || header.insert(name, i).is_some() {
            return Err(CompareError::InvalidInput("Empty or duplicate CSV header"));
        }
    }
    Ok(Csv {
        header,
        rows: rows.collect(),
    })
}

fn key_index<'a>(
    csv: &'a Csv,
    columns: &[String],
    ctx: &CompareContext,
) -> CompareResult<BTreeMap<Vec<&'a str>, usize>> {
    let mut positions = Vec::new();
    for col in columns {
        positions.push(
            *csv.header
                .get(col)
                .ok_or(CompareError::InvalidInput("Missing CSV key column"))?,
        );
    }
    let mut index = BTreeMap::new();
    for (i, row) in csv.rows.iter().enumerate() {
        ctx.check_cancelled()?;
        let key: Vec<&str> = positions.iter().map(|&p| row[p].as_str()).collect();
        if index.insert(key, i).is_some() {
            return Err(CompareError::InvalidInput("Duplicate CSV record key"));
        }
    }
    Ok(index)
}

fn csv_row(
    a: Option<&Vec<String>>,
    b: Option<&Vec<String>>,
    id: impl FnOnce() -> CsvRowId,
    common: &[(&str, usize, usize)],
    out: &mut Vec<CsvRowDifference>,
    budget: &mut usize,
    ctx: &mut CompareContext,
) -> CompareResult<()> {
    ctx.check_cancelled()?;
    let mut columns = Vec::new();
    let change = match (a, b) {
        (Some(a), Some(b)) => {
            for &(name, i, j) in common {
                if a[i] != b[j] {
                    output_budget(budget, name.len())?;
                    columns.push(name.to_owned());
                }
            }
            if columns.is_empty() {
                return Ok(());
            }
            StructuredChange::Modified
        }
        (None, Some(_)) => StructuredChange::Added,
        (Some(_), None) => StructuredChange::Removed,
        (None, None) => return Ok(()),
    };
    ctx.record_difference()?;
    let row = id();
    if let CsvRowId::Key(key) = &row {
        for part in key {
            output_budget(budget, part.len())?;
        }
    }
    out.push(CsvRowDifference {
        row,
        change,
        columns,
    });
    Ok(())
}

/// Strict comma-separated UTF-8 with required unique headers, quoted fields and multiline cells.
/// Header order is ignored. With key columns, row order is ignored and duplicate keys are errors.
/// Schema changes are reported once; row changes report only differing common columns.
pub fn compare_csv_files(
    left: impl AsRef<Path>,
    right: impl AsRef<Path>,
    options: &CsvCompareOptions,
    ctx: &mut CompareContext,
) -> CompareResult<CsvComparison> {
    if options.key_columns.len() > MAX_COLUMNS
        || options
            .key_columns
            .iter()
            .try_fold(0usize, |n, s| n.checked_add(s.len()))
            .is_none_or(|n| n > MAX_BYTES as usize)
        || options.key_columns.iter().collect::<BTreeSet<_>>().len() != options.key_columns.len()
    {
        return Err(CompareError::InvalidInput("Invalid CSV key columns"));
    }
    let (a, b, x, y) = inputs(left.as_ref(), right.as_ref(), ctx)?;
    let x = parse_csv(&x, ctx)?;
    let y = parse_csv(&y, ctx)?;
    let mut budget = MAX_OUTPUT_BYTES;
    let mut result = CsvComparison {
        added_columns: Vec::new(),
        removed_columns: Vec::new(),
        rows: Vec::new(),
    };
    let mut common = Vec::new();
    for (name, &i) in &x.header {
        if let Some(&j) = y.header.get(name) {
            common.push((name.as_str(), i, j));
        } else {
            ctx.record_difference()?;
            output_budget(&mut budget, name.len())?;
            result.removed_columns.push(name.clone());
        }
    }
    for name in y.header.keys() {
        if !x.header.contains_key(name) {
            ctx.record_difference()?;
            output_budget(&mut budget, name.len())?;
            result.added_columns.push(name.clone());
        }
    }
    if options.key_columns.is_empty() {
        for i in 0..x.rows.len().max(y.rows.len()) {
            csv_row(
                x.rows.get(i),
                y.rows.get(i),
                || CsvRowId::Position(i),
                &common,
                &mut result.rows,
                &mut budget,
                ctx,
            )?;
        }
    } else {
        let left = key_index(&x, &options.key_columns, ctx)?;
        let right = key_index(&y, &options.key_columns, ctx)?;
        for (key, &i) in &left {
            csv_row(
                Some(&x.rows[i]),
                right.get(key).map(|&j| &y.rows[j]),
                || CsvRowId::Key(key.iter().map(|s| (*s).to_owned()).collect()),
                &common,
                &mut result.rows,
                &mut budget,
                ctx,
            )?;
        }
        for (key, &j) in &right {
            if !left.contains_key(key) {
                csv_row(
                    None,
                    Some(&y.rows[j]),
                    || CsvRowId::Key(key.iter().map(|s| (*s).to_owned()).collect()),
                    &common,
                    &mut result.rows,
                    &mut budget,
                    ctx,
                )?;
            }
        }
    }
    a.verify(ctx)?;
    b.verify(ctx)?;
    Ok(result)
}
