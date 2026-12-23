//! Text primitives shared by every crate.
//!
//! Offset conventions (deliberate, see design doc §3.5.1):
//! - Rust side works with UTF-8 byte offsets (`TextRange`, `Span::byte_start/byte_end`).
//! - Frontend edits (CodeMirror) arrive as UTF-16 code-unit offsets (`TextEdit`).
//! - `Span` carries both representations plus 1-based line / UTF-16 column.

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct FileId(pub u32);

/// Half-open byte range `[start, end)` inside a single document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TextRange {
    pub start: u32,
    pub end: u32,
}

impl TextRange {
    pub const fn new(start: u32, end: u32) -> Self {
        Self { start, end }
    }

    pub const fn is_empty(&self) -> bool {
        self.start >= self.end
    }

    pub fn len(&self) -> u32 {
        self.end.saturating_sub(self.start)
    }
}

/// 1-based line, 1-based UTF-16 column (the unit JS strings / CodeMirror use).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Position {
    pub line: u32,
    pub col_utf16: u32,
}

/// A fully resolved span, safe to hand to the frontend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub file: FileId,
    pub byte_start: u32,
    pub byte_end: u32,
    pub line_start: u32,
    pub col_start_utf16: u32,
    pub line_end: u32,
    pub col_end_utf16: u32,
}

impl Span {
    pub fn is_empty(&self) -> bool {
        self.byte_start >= self.byte_end
    }
}

/// Line index for a single immutable document snapshot.
#[derive(Debug, Clone)]
pub struct LineIndex {
    /// Byte offset where each line starts. Always begins with 0.
    line_starts: Vec<u32>,
    len: u32,
}

impl LineIndex {
    pub fn new(text: &str) -> Self {
        let mut line_starts = vec![0u32];
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push((i + 1) as u32);
            }
        }
        Self {
            line_starts,
            len: text.len() as u32,
        }
    }

    pub fn line_count(&self) -> u32 {
        self.line_starts.len() as u32
    }

    pub fn len_bytes(&self) -> u32 {
        self.len
    }

    pub fn line_start_byte(&self, line: u32) -> Option<u32> {
        if line == 0 {
            return None;
        }
        self.line_starts.get((line - 1) as usize).copied()
    }

    /// Position of a byte offset. `byte` is clamped to `len` and then moved down
    /// to the nearest char boundary when `text` is supplied.
    pub fn position(&self, text: &str, byte: u32) -> Position {
        let mut b = byte.min(self.len);
        while b > 0 && !text.is_char_boundary(b as usize) {
            b -= 1;
        }
        let idx = match self.line_starts.partition_point(|&s| s <= b) {
            0 => 0,
            n => n - 1,
        };
        let line_start = self.line_starts[idx] as usize;
        let col_utf16 = text[line_start..b as usize].encode_utf16().count() as u32 + 1;
        Position {
            line: idx as u32 + 1,
            col_utf16,
        }
    }

    pub fn span(&self, file: FileId, text: &str, range: TextRange) -> Span {
        let start = self.position(text, range.start);
        let end = self.position(text, range.end);
        Span {
            file,
            byte_start: range.start,
            byte_end: range.end,
            line_start: start.line,
            col_start_utf16: start.col_utf16,
            line_end: end.line,
            col_end_utf16: end.col_utf16,
        }
    }
}

/// Convert a UTF-16 code-unit offset (JS side) into a UTF-8 byte offset.
/// Returns `None` when the offset splits a surrogate pair or is out of range.
pub fn utf16_to_byte(text: &str, utf16_offset: u32) -> Option<u32> {
    let mut units = 0u32;
    for (byte_idx, ch) in text.char_indices() {
        if units == utf16_offset {
            return Some(byte_idx as u32);
        }
        units += ch.len_utf16() as u32;
        if units > utf16_offset {
            // Offset landed in the middle of a surrogate pair.
            return None;
        }
    }
    if units == utf16_offset {
        Some(text.len() as u32)
    } else {
        None
    }
}

/// Convert a UTF-8 byte offset into a UTF-16 code-unit offset.
pub fn byte_to_utf16(text: &str, byte_offset: u32) -> Option<u32> {
    if byte_offset as usize > text.len() || !text.is_char_boundary(byte_offset as usize) {
        return None;
    }
    Some(text[..byte_offset as usize].encode_utf16().count() as u32)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextEdit {
    pub start_utf16: u32,
    pub end_utf16: u32,
    pub new_text: String,
}

impl TextEdit {
    pub fn new(start_utf16: u32, end_utf16: u32, new_text: impl Into<String>) -> Self {
        Self {
            start_utf16,
            end_utf16,
            new_text: new_text.into(),
        }
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum EditError {
    #[error("edit range is reversed or outside the document: [{start}, {end}) for length {len}")]
    RangeOutOfBounds { start: u32, end: u32, len: u32 },
    #[error("edit range splits a UTF-16 surrogate pair: [{start}, {end})")]
    SplitsSurrogate { start: u32, end: u32 },
    #[error("edits overlap at UTF-16 offset {at}")]
    OverlappingEdits { at: u32 },
}

/// Apply a batch of UTF-16 `TextEdit`s. Edits are sorted by start; overlapping
/// ranges are rejected (callers should produce disjoint edits).
pub fn apply_edits(text: &str, edits: &[TextEdit]) -> Result<String, EditError> {
    if edits.is_empty() {
        return Ok(text.to_string());
    }
    let mut resolved: Vec<(u32, u32, &str)> = Vec::with_capacity(edits.len());
    for edit in edits {
        if edit.start_utf16 > edit.end_utf16 {
            return Err(EditError::RangeOutOfBounds {
                start: edit.start_utf16,
                end: edit.end_utf16,
                len: text.encode_utf16().count() as u32,
            });
        }
        let start = utf16_to_byte(text, edit.start_utf16).ok_or(EditError::SplitsSurrogate {
            start: edit.start_utf16,
            end: edit.end_utf16,
        })?;
        let end = utf16_to_byte(text, edit.end_utf16).ok_or(EditError::SplitsSurrogate {
            start: edit.start_utf16,
            end: edit.end_utf16,
        })?;
        resolved.push((start, end, edit.new_text.as_str()));
    }
    resolved.sort_by_key(|(start, end, _)| (*start, *end));
    for pair in resolved.windows(2) {
        if pair[0].1 > pair[1].0 {
            return Err(EditError::OverlappingEdits { at: pair[1].0 });
        }
    }
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0u32;
    for (start, end, new_text) in resolved {
        out.push_str(&text[cursor as usize..start as usize]);
        out.push_str(new_text);
        cursor = end;
    }
    out.push_str(&text[cursor as usize..]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_use_utf16_columns() {
        let text = "ab\n中文x\n";
        let index = LineIndex::new(text);
        assert_eq!(index.line_count(), 3);
        let pos = index.position(text, text.find('x').unwrap() as u32);
        // "中文" = 2 UTF-16 units, so 'x' is column 3 (1-based).
        assert_eq!(pos, Position { line: 2, col_utf16: 3 });
        let pos_cn = index.position(text, text.find('中').unwrap() as u32);
        assert_eq!(pos_cn, Position { line: 2, col_utf16: 1 });
    }

    #[test]
    fn emoji_offsets_round_trip() {
        let text = "a😀b";
        let byte_b = text.find('b').unwrap() as u32;
        let utf16_b = byte_to_utf16(text, byte_b).unwrap();
        assert_eq!(utf16_b, 3); // 'a' = 1, '😀' = 2
        assert_eq!(utf16_to_byte(text, utf16_b), Some(byte_b));
        assert_eq!(utf16_to_byte(text, 2), None); // splits surrogate pair
    }

    #[test]
    fn apply_edits_sorts_and_rejects_overlap() {
        let text = "hello world";
        let edits = vec![
            TextEdit::new(6, 11, "hnx"),
            TextEdit::new(0, 5, "Hi"),
        ];
        assert_eq!(apply_edits(text, &edits).unwrap(), "Hi hnx");

        let bad = vec![TextEdit::new(0, 5, "x"), TextEdit::new(4, 7, "y")];
        assert!(matches!(
            apply_edits(text, &bad),
            Err(EditError::OverlappingEdits { .. })
        ));
    }

    #[test]
    fn cjk_edit_offsets() {
        let text = "<Name>中文</Name>";
        let start = text.find("中文").unwrap();
        let utf16_start = byte_to_utf16(text, start as u32).unwrap();
        let utf16_end = utf16_start + 2;
        let out = apply_edits(
            text,
            &[TextEdit::new(utf16_start, utf16_end, "扩展")],
        )
        .unwrap();
        assert_eq!(out, "<Name>扩展</Name>");
    }
}
