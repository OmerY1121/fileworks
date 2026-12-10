use super::{
    CompareContext, CompareError, CompareMode, CompareResult, FileSnapshot, MAX_BYTES,
    MAX_DIFF_CELLS, TextEdit, TextEncoding, diff, intern, lines, read_text,
};
use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;

const MAX_OUTPUT_BYTES: usize = 3 * MAX_BYTES as usize;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct MergeConflict {
    pub id: usize,
    /// Half-open range in the original Base, measured in lines.
    pub base_lines: Range<usize>,
    pub base: String,
    pub local: String,
    pub incoming: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub enum MergeChunk {
    Resolved(String),
    Conflict(MergeConflict),
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub enum MergeChoice {
    Base,
    Local,
    Incoming,
    Custom(String),
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MergeResolution {
    pub conflict_id: usize,
    pub choice: MergeChoice,
}

/// An in-memory preview only. Output encoding is intentionally not selected here.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct MergePreview {
    pub base_encoding: TextEncoding,
    pub local_encoding: TextEncoding,
    pub incoming_encoding: TextEncoding,
    chunks: Vec<MergeChunk>,
    conflict_count: usize,
}

fn append(out: &mut String, text: &str, context: &CompareContext) -> CompareResult<()> {
    context.check_cancelled()?;
    if text.len() > MAX_OUTPUT_BYTES - out.len() {
        return Err(CompareError::LimitExceeded(
            "Merge output size limit exceeded",
        ));
    }
    out.push_str(text);
    Ok(())
}

impl MergePreview {
    pub fn chunks(&self) -> &[MergeChunk] {
        &self.chunks
    }

    pub fn conflict_count(&self) -> usize {
        self.conflict_count
    }

    /// Every conflict must have exactly one explicit decision. No files are written.
    pub fn resolve(
        &self,
        decisions: &[MergeResolution],
        context: &CompareContext,
    ) -> CompareResult<String> {
        context.check_cancelled()?;
        if decisions.len() != self.conflict_count {
            return Err(CompareError::InvalidInput(
                "Every merge conflict requires a decision",
            ));
        }
        let mut choices = vec![None; self.conflict_count];
        for decision in decisions {
            context.check_cancelled()?;
            let index = decision
                .conflict_id
                .checked_sub(1)
                .ok_or(CompareError::InvalidInput("Unknown merge conflict"))?;
            let slot = choices
                .get_mut(index)
                .ok_or(CompareError::InvalidInput("Unknown merge conflict"))?;
            if slot.replace(&decision.choice).is_some() {
                return Err(CompareError::InvalidInput("Duplicate merge decision"));
            }
        }
        let mut output = String::new();
        for chunk in &self.chunks {
            context.check_cancelled()?;
            let text = match chunk {
                MergeChunk::Resolved(text) => text,
                MergeChunk::Conflict(conflict) => match choices[conflict.id - 1]
                    .ok_or(CompareError::InvalidInput("Missing merge decision"))?
                {
                    MergeChoice::Base => &conflict.base,
                    MergeChoice::Local => &conflict.local,
                    MergeChoice::Incoming => &conflict.incoming,
                    MergeChoice::Custom(text) => {
                        if text.len() > MAX_OUTPUT_BYTES - output.len() {
                            return Err(CompareError::LimitExceeded(
                                "Merge output size limit exceeded",
                            ));
                        }
                        for (i, ch) in text.chars().enumerate() {
                            if i % 4096 == 0 {
                                context.check_cancelled()?;
                            }
                            if ch.is_control() && !matches!(ch, '\t' | '\n' | '\r' | '\u{000c}') {
                                return Err(CompareError::InvalidInput(
                                    "Unsupported merge control character",
                                ));
                            }
                        }
                        text
                    }
                },
            };
            append(&mut output, text, context)?;
        }
        context.check_cancelled()?;
        Ok(output)
    }
}

struct Source<'a> {
    text: &'a str,
    lines: &'a [Range<usize>],
}

impl Source<'_> {
    fn slice(&self, range: Range<usize>) -> &str {
        let start = self
            .lines
            .get(range.start)
            .map_or(self.text.len(), |r| r.start);
        let end = self
            .lines
            .get(range.end)
            .map_or(self.text.len(), |r| r.start);
        &self.text[start..end]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Side {
    Local,
    Incoming,
}

struct Tagged<'a> {
    side: Side,
    edit: &'a TextEdit,
}

fn projection(
    base: &Source<'_>,
    variant: &Source<'_>,
    range: Range<usize>,
    group: &[Tagged<'_>],
    side: Side,
    context: &CompareContext,
) -> CompareResult<String> {
    let mut text = String::new();
    let mut cursor = range.start;
    for tagged in group.iter().filter(|e| e.side == side) {
        let edit = tagged.edit;
        append(&mut text, base.slice(cursor..edit.left.start), context)?;
        append(&mut text, variant.slice(edit.right.clone()), context)?;
        cursor = edit.left.end;
    }
    append(&mut text, base.slice(cursor..range.end), context)?;
    Ok(text)
}

fn push_resolved(
    chunks: &mut Vec<MergeChunk>,
    text: &str,
    context: &CompareContext,
) -> CompareResult<()> {
    if text.is_empty() {
        return Ok(());
    }
    if let Some(MergeChunk::Resolved(previous)) = chunks.last_mut() {
        append(previous, text, context)
    } else {
        context.check_cancelled()?;
        chunks.push(MergeChunk::Resolved(text.to_owned()));
        Ok(())
    }
}

/// Exact line-based three-way merge of Base, Local and Incoming. Insertions at the
/// boundary of another edit are conservatively grouped with that edit. The LCS
/// alignment is deterministic but cannot infer the intent of repeated lines.
/// No whitespace normalization, conflict markers or file writes are performed.
pub fn merge_text_files(
    base: impl AsRef<Path>,
    local: impl AsRef<Path>,
    incoming: impl AsRef<Path>,
    context: &mut CompareContext,
) -> CompareResult<MergePreview> {
    context.check_cancelled()?;
    if context.options().mode != CompareMode::Content {
        return Err(CompareError::InvalidInput("Merge requires content mode"));
    }
    let bs = FileSnapshot::capture(base, context)?;
    let ls = FileSnapshot::capture(local, context)?;
    let ins = FileSnapshot::capture(incoming, context)?;
    if [&bs, &ls, &ins].iter().any(|s| s.bytes() > MAX_BYTES) {
        return Err(CompareError::LimitExceeded(
            "Merge input size limit exceeded",
        ));
    }
    context.require_read_budget(bs.bytes() + ls.bytes() + ins.bytes())?;
    let (base_encoding, bt) = read_text(&bs, context)?;
    let (local_encoding, lt) = read_text(&ls, context)?;
    let (incoming_encoding, it) = read_text(&ins, context)?;
    let bl = lines(&bt, context)?;
    let ll = lines(&lt, context)?;
    let il = lines(&it, context)?;
    let base = Source {
        text: &bt,
        lines: &bl,
    };
    let local = Source {
        text: &lt,
        lines: &ll,
    };
    let incoming = Source {
        text: &it,
        lines: &il,
    };
    let mut chunks = Vec::new();
    let mut conflict_count = 0;
    // Identical sides or a single changed side need no quadratic diff table.
    if lt == it || bt == it {
        push_resolved(&mut chunks, &lt, context)?;
    } else if bt == lt {
        push_resolved(&mut chunks, &it, context)?;
    } else {
        let mut map = HashMap::new();
        let b = intern(bl.iter().map(|r| &bt[r.clone()]), &mut map, context)?;
        let l = intern(ll.iter().map(|r| &lt[r.clone()]), &mut map, context)?;
        let i = intern(il.iter().map(|r| &it[r.clone()]), &mut map, context)?;
        drop(map);
        let mut work = MAX_DIFF_CELLS;
        let le = diff(&b, &l, &mut work, context)?;
        let ie = diff(&b, &i, &mut work, context)?;
        let mut edits: Vec<Tagged<'_>> = Vec::with_capacity(le.len() + ie.len());
        // Merge two already sorted edit lists in linear time.
        let (mut a, mut b) = (le.iter().peekable(), ie.iter().peekable());
        while a.peek().is_some() || b.peek().is_some() {
            context.check_cancelled()?;
            let take_local = match (a.peek(), b.peek()) {
                (Some(l), Some(i)) => (l.left.start, l.left.end) <= (i.left.start, i.left.end),
                (Some(_), None) => true,
                _ => false,
            };
            edits.push(if take_local {
                Tagged {
                    side: Side::Local,
                    edit: a.next().unwrap(),
                }
            } else {
                Tagged {
                    side: Side::Incoming,
                    edit: b.next().unwrap(),
                }
            });
        }
        let mut cursor = 0;
        let mut pos = 0;
        while pos < edits.len() {
            context.check_cancelled()?;
            let first = &edits[pos].edit.left;
            let start = first.start;
            let mut end = first.end;
            let mut end_insertion = first.is_empty();
            let mut next = pos + 1;
            while let Some(tag) = edits.get(next) {
                context.check_cancelled()?;
                let r = &tag.edit.left;
                if !(r.start < end || (r.start == end && (r.is_empty() || end_insertion))) {
                    break;
                }
                if r.end > end {
                    end = r.end;
                    end_insertion = r.is_empty();
                } else if r.end == end && r.is_empty() {
                    end_insertion = true;
                }
                next += 1;
            }
            push_resolved(&mut chunks, base.slice(cursor..start), context)?;
            let range = start..end;
            let group = &edits[pos..next];
            let original = base.slice(range.clone());
            let lp = projection(&base, &local, range.clone(), group, Side::Local, context)?;
            let ip = projection(
                &base,
                &incoming,
                range.clone(),
                group,
                Side::Incoming,
                context,
            )?;
            if lp == ip || ip == original {
                push_resolved(&mut chunks, &lp, context)?;
            } else if lp == original {
                push_resolved(&mut chunks, &ip, context)?;
            } else {
                conflict_count += 1;
                chunks.push(MergeChunk::Conflict(MergeConflict {
                    id: conflict_count,
                    base_lines: range,
                    base: original.to_owned(),
                    local: lp,
                    incoming: ip,
                }));
            }
            cursor = end;
            pos = next;
        }
        push_resolved(&mut chunks, base.slice(cursor..bl.len()), context)?;
    }
    bs.verify(context)?;
    ls.verify(context)?;
    ins.verify(context)?;
    context.check_cancelled()?;
    Ok(MergePreview {
        base_encoding,
        local_encoding,
        incoming_encoding,
        chunks,
        conflict_count,
    })
}
