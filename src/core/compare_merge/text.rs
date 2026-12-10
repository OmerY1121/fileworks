use super::{CompareContext, CompareError, CompareMode, CompareResult, FileSnapshot};
use std::borrow::Cow;
use std::collections::HashMap;
use std::io::{self, Read};
use std::ops::Range;
use std::path::Path;

const MAX_BYTES: u64 = 4 * 1024 * 1024;
const MAX_LINES: usize = 100_000;
const MAX_TOKENS: usize = 100_000;
const MAX_DIFF_CELLS: usize = 4_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum TextEncoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum TextWhitespace {
    #[default]
    Exact,
    IgnoreTrailing,
    IgnoreAll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum TextDetail {
    #[default]
    None,
    Word,
    Character,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
pub struct TextCompareOptions {
    pub whitespace: TextWhitespace,
    pub ignore_line_endings: bool,
    pub detail: TextDetail,
}

/// Half-open ranges. Line edits use line indices; inline edits use decoded UTF-8 byte offsets.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct TextEdit {
    pub left: Range<usize>,
    pub right: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct TextComparison {
    pub options: TextCompareOptions,
    pub left_encoding: TextEncoding,
    pub right_encoding: TextEncoding,
    pub left_text: String,
    pub right_text: String,
    /// Byte ranges include line terminators, if present. No synthetic final empty line.
    pub left_lines: Vec<Range<usize>>,
    pub right_lines: Vec<Range<usize>>,
    pub line_edits: Vec<TextEdit>,
    /// Raw inline differences for positionally paired changed lines, excluding terminators.
    pub inline_edits: Vec<TextEdit>,
}

impl TextComparison {
    /// Equality under selected text options, not necessarily byte identity.
    pub fn equivalent(&self) -> bool {
        self.line_edits.is_empty()
    }
}

fn decode(bytes: Vec<u8>, context: &CompareContext) -> CompareResult<(TextEncoding, String)> {
    let (encoding, text) = if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        if bytes.starts_with(&[0xff, 0xfe, 0, 0]) || !bytes.len().is_multiple_of(2) {
            return Err(CompareError::InvalidInput(
                "Unsupported or invalid text encoding",
            ));
        }
        let le = bytes[0] == 0xff;
        let units = bytes[2..].as_chunks::<2>().0.iter().map(|b| {
            if le {
                u16::from_le_bytes([b[0], b[1]])
            } else {
                u16::from_be_bytes([b[0], b[1]])
            }
        });
        let mut text = String::new();
        for (i, item) in char::decode_utf16(units).enumerate() {
            if i.is_multiple_of(4096) {
                context.check_cancelled()?;
            }
            text.push(item.map_err(|_| CompareError::InvalidInput("Invalid UTF-16"))?);
            if text.len() as u64 > MAX_BYTES {
                return Err(CompareError::LimitExceeded(
                    "Decoded text size limit exceeded",
                ));
            }
        }
        (
            if le {
                TextEncoding::Utf16Le
            } else {
                TextEncoding::Utf16Be
            },
            text,
        )
    } else {
        let mut text =
            String::from_utf8(bytes).map_err(|_| CompareError::InvalidInput("Invalid UTF-8"))?;
        let encoding = if text.starts_with('\u{feff}') {
            drop(text.drain(..3));
            TextEncoding::Utf8Bom
        } else {
            TextEncoding::Utf8
        };
        (encoding, text)
    };
    for (i, ch) in text.chars().enumerate() {
        if i.is_multiple_of(4096) {
            context.check_cancelled()?;
        }
        if ch.is_control() && !matches!(ch, '\t' | '\n' | '\r' | '\u{000c}') {
            return Err(CompareError::InvalidInput(
                "Binary or unsupported control character",
            ));
        }
    }
    Ok((encoding, text))
}

fn read_text(
    snapshot: &FileSnapshot,
    context: &mut CompareContext,
) -> CompareResult<(TextEncoding, String)> {
    let (mut file, metadata) = snapshot.open_for_comparison()?;
    let mut bytes = vec![0; snapshot.bytes() as usize];
    let mut offset = 0;
    while offset < bytes.len() {
        context.check_cancelled()?;
        let end = (offset + 64 * 1024).min(bytes.len());
        match file.read(&mut bytes[offset..end]) {
            Ok(0) => return Err(CompareError::SnapshotChanged),
            Ok(n) => {
                context.account_read(n as u64)?;
                offset += n;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        }
    }
    snapshot.verify_handle(&file, &metadata)?;
    decode(bytes, context)
}

fn lines(text: &str, context: &CompareContext) -> CompareResult<Vec<Range<usize>>> {
    let bytes = text.as_bytes();
    let mut result = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        if i % 4096 < 2 {
            context.check_cancelled()?;
        }
        match bytes[i] {
            b'\r' => {
                i += 1;
                if bytes.get(i) == Some(&b'\n') {
                    i += 1;
                }
            }
            b'\n' => i += 1,
            _ => {
                i += 1;
                continue;
            }
        }
        if result.len() == MAX_LINES {
            return Err(CompareError::LimitExceeded("Text line limit exceeded"));
        }
        result.push(start..i);
        start = i;
    }
    if start < bytes.len() {
        if result.len() == MAX_LINES {
            return Err(CompareError::LimitExceeded("Text line limit exceeded"));
        }
        result.push(start..bytes.len());
    }
    Ok(result)
}

fn split_ending(line: &str) -> (&str, &str) {
    for ending in ["\r\n", "\n", "\r"] {
        if let Some(body) = line.strip_suffix(ending) {
            return (body, ending);
        }
    }
    (line, "")
}

fn line_key(line: &str, options: TextCompareOptions) -> (Cow<'_, str>, &str) {
    let (body, ending) = split_ending(line);
    let body = match options.whitespace {
        TextWhitespace::Exact => Cow::Borrowed(body),
        TextWhitespace::IgnoreTrailing => Cow::Borrowed(body.trim_end_matches(char::is_whitespace)),
        TextWhitespace::IgnoreAll => {
            if body.chars().any(char::is_whitespace) {
                Cow::Owned(body.chars().filter(|c| !c.is_whitespace()).collect())
            } else {
                Cow::Borrowed(body)
            }
        }
    };
    // Ignore ending style, but preserve whether the final line has a terminator.
    let ending = if options.ignore_line_endings && !ending.is_empty() {
        "\n"
    } else {
        ending
    };
    (body, ending)
}

fn intern<K: Eq + std::hash::Hash>(
    keys: impl IntoIterator<Item = K>,
    map: &mut HashMap<K, u32>,
    context: &CompareContext,
) -> CompareResult<Vec<u32>> {
    let mut ids = Vec::new();
    for key in keys {
        context.check_cancelled()?;
        let next = map.len() as u32;
        ids.push(*map.entry(key).or_insert(next));
    }
    Ok(ids)
}

/// Exact LCS edit hunks with common prefix/suffix trimming and a shared work cap.
/// A difficult input fails explicitly rather than silently returning an approximate diff.
fn diff(
    a: &[u32],
    b: &[u32],
    work: &mut usize,
    context: &mut CompareContext,
) -> CompareResult<Vec<TextEdit>> {
    let mut prefix = 0usize;
    while prefix < a.len().min(b.len()) && a[prefix] == b[prefix] {
        if prefix.is_multiple_of(4096) {
            context.check_cancelled()?;
        }
        prefix += 1;
    }
    let mut ae = a.len();
    let mut be = b.len();
    while ae > prefix && be > prefix && a[ae - 1] == b[be - 1] {
        if ae.is_multiple_of(4096) {
            context.check_cancelled()?;
        }
        ae -= 1;
        be -= 1;
    }
    let a = &a[prefix..ae];
    let b = &b[prefix..be];
    if a.is_empty() || b.is_empty() {
        if a.is_empty() && b.is_empty() {
            return Ok(Vec::new());
        }
        context.record_difference()?;
        return Ok(vec![TextEdit {
            left: prefix..ae,
            right: prefix..be,
        }]);
    }
    let width = b.len() + 1;
    let cells = (a.len() + 1)
        .checked_mul(width)
        .ok_or(CompareError::LimitExceeded("Text diff work limit exceeded"))?;
    if cells > *work {
        return Err(CompareError::LimitExceeded("Text diff work limit exceeded"));
    }
    *work -= cells;
    let mut table = vec![0u32; cells];
    for i in (0..a.len()).rev() {
        context.check_cancelled()?;
        for j in (0..b.len()).rev() {
            if j.is_multiple_of(4096) {
                context.check_cancelled()?;
            }
            table[i * width + j] = if a[i] == b[j] {
                1 + table[(i + 1) * width + j + 1]
            } else {
                table[(i + 1) * width + j].max(table[i * width + j + 1])
            };
        }
    }
    let mut edits = Vec::new();
    let (mut i, mut j) = (0usize, 0usize);
    while i < a.len() || j < b.len() {
        context.check_cancelled()?;
        if i < a.len() && j < b.len() && a[i] == b[j] {
            i += 1;
            j += 1;
            continue;
        }
        let (si, sj) = (i, j);
        while i < a.len() || j < b.len() {
            if i < a.len() && j < b.len() && a[i] == b[j] {
                break;
            }
            if (i + j).is_multiple_of(4096) {
                context.check_cancelled()?;
            }
            if j == b.len()
                || (i < a.len() && table[(i + 1) * width + j] >= table[i * width + j + 1])
            {
                i += 1;
            } else {
                j += 1;
            }
        }
        context.record_difference()?;
        edits.push(TextEdit {
            left: prefix + si..prefix + i,
            right: prefix + sj..prefix + j,
        });
    }
    Ok(edits)
}

fn token_class(ch: char) -> u8 {
    if ch.is_alphanumeric() || ch == '_' {
        1
    } else if ch.is_whitespace() {
        2
    } else {
        0
    }
}

fn tokens(
    text: &str,
    detail: TextDetail,
    context: &CompareContext,
) -> CompareResult<Vec<Range<usize>>> {
    let mut spans: Vec<Range<usize>> = Vec::new();
    let mut previous = 0;
    for (n, (i, ch)) in text.char_indices().enumerate() {
        if n.is_multiple_of(4096) {
            context.check_cancelled()?;
        }
        let class = token_class(ch);
        if detail == TextDetail::Word
            && class != 0
            && class == previous
            && let Some(last) = spans.last_mut()
        {
            last.end = i + ch.len_utf8();
            continue;
        }
        if spans.len() == MAX_TOKENS {
            return Err(CompareError::LimitExceeded(
                "Text inline token limit exceeded",
            ));
        }
        spans.push(i..i + ch.len_utf8());
        previous = class;
    }
    Ok(spans)
}

fn byte_span(
    tokens: &[Range<usize>],
    range: Range<usize>,
    len: usize,
    base: usize,
) -> Range<usize> {
    let start = tokens.get(range.start).map_or(len, |r| r.start);
    let end = if range.is_empty() {
        start
    } else {
        tokens[range.end - 1].end
    };
    base + start..base + end
}

fn inline(
    a: &str,
    b: &str,
    abase: usize,
    bbase: usize,
    detail: TextDetail,
    work: &mut usize,
    context: &mut CompareContext,
) -> CompareResult<Vec<TextEdit>> {
    if a == b {
        return Ok(Vec::new());
    }
    let at = tokens(a, detail, context)?;
    let bt = tokens(b, detail, context)?;
    let mut map = HashMap::new();
    let ai = intern(at.iter().map(|r| &a[r.clone()]), &mut map, context)?;
    let bi = intern(bt.iter().map(|r| &b[r.clone()]), &mut map, context)?;
    Ok(diff(&ai, &bi, work, context)?
        .into_iter()
        .map(|e| TextEdit {
            left: byte_span(&at, e.left, a.len(), abase),
            right: byte_span(&bt, e.right, b.len(), bbase),
        })
        .collect())
}

/// Read-only, bounded text comparison. Input files are revalidated before success.
/// Supports UTF-8 (optional BOM) and BOM-marked UTF-16; other encodings are rejected.
/// Character detail uses Unicode scalar values, not grapheme clusters.
pub fn compare_text_files(
    left: impl AsRef<Path>,
    right: impl AsRef<Path>,
    options: TextCompareOptions,
    context: &mut CompareContext,
) -> CompareResult<TextComparison> {
    context.check_cancelled()?;
    if context.options().mode != CompareMode::Content {
        return Err(CompareError::InvalidInput(
            "Text comparison requires content mode",
        ));
    }
    let left = FileSnapshot::capture(left, context)?;
    let right = FileSnapshot::capture(right, context)?;
    if left.bytes() > MAX_BYTES || right.bytes() > MAX_BYTES {
        return Err(CompareError::LimitExceeded(
            "Text input size limit exceeded",
        ));
    }
    context.require_read_budget(left.bytes() + right.bytes())?;
    let (left_encoding, left_text) = read_text(&left, context)?;
    let (right_encoding, right_text) = read_text(&right, context)?;
    let left_lines = lines(&left_text, context)?;
    let right_lines = lines(&right_text, context)?;
    let mut work = MAX_DIFF_CELLS;
    let line_edits = {
        let mut map = HashMap::new();
        let a = intern(
            left_lines
                .iter()
                .map(|r| line_key(&left_text[r.clone()], options)),
            &mut map,
            context,
        )?;
        let b = intern(
            right_lines
                .iter()
                .map(|r| line_key(&right_text[r.clone()], options)),
            &mut map,
            context,
        )?;
        diff(&a, &b, &mut work, context)?
    };
    let mut inline_edits = Vec::new();
    if options.detail != TextDetail::None {
        for edit in &line_edits {
            for (i, j) in edit.left.clone().zip(edit.right.clone()) {
                context.check_cancelled()?;
                let a = &left_lines[i];
                let b = &right_lines[j];
                inline_edits.extend(inline(
                    split_ending(&left_text[a.clone()]).0,
                    split_ending(&right_text[b.clone()]).0,
                    a.start,
                    b.start,
                    options.detail,
                    &mut work,
                    context,
                )?);
            }
        }
    }
    left.verify(context)?;
    right.verify(context)?;
    context.check_cancelled()?;
    Ok(TextComparison {
        options,
        left_encoding,
        right_encoding,
        left_text,
        right_text,
        left_lines,
        right_lines,
        line_edits,
        inline_edits,
    })
}

mod merge;
pub use merge::{
    MergeChoice, MergeChunk, MergeConflict, MergePreview, MergeResolution, merge_text_files,
};
