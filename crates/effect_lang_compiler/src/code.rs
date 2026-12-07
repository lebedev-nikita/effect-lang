//! Generated code as a sequence of pieces, each either copied from the source or synthesized.
//!
//! Rendering produces the text together with a span map in the shape TypeScript's content
//! mapper protocol expects, and a standard source map.

use crate::ast::Span;

/// Language-service features that a mapped span takes part in. See `SpanMapFeature` in
/// TypeScript's content mapper schema.
pub const FEATURES_NONE: u32 = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Identical text in both files.
    Verbatim = 0,
    /// A rewritten span: positions inside clamp to its ends.
    Atom = 1,
    /// Like an atom, but messages show the original text.
    Alias = 2,
}

#[derive(Debug, Clone)]
enum Piece {
    Src {
        start: u32,
        end: u32,
    },
    Text(String),
    Mapped {
        text: String,
        span: Span,
        kind: Kind,
        features: Option<u32>,
    },
}

#[derive(Debug, Clone, Default)]
pub struct Code(Vec<Piece>);

/// One span map entry: `[virtualStart, virtualLength, originalStart, originalLength, kind, features?]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mapping {
    pub virtual_start: u32,
    pub virtual_len: u32,
    pub original_start: u32,
    pub original_len: u32,
    pub kind: Kind,
    pub features: Option<u32>,
}

impl Code {
    pub fn new() -> Self {
        Code(Vec::new())
    }

    /// Source text copied as written.
    pub fn src(span: Span) -> Self {
        let mut c = Code::new();
        c.push_src(span);
        c
    }

    pub fn text(s: impl Into<String>) -> Self {
        let mut c = Code::new();
        c.push_text(s);
        c
    }

    pub fn push_src(&mut self, span: Span) {
        if span.start < span.end {
            self.0.push(Piece::Src {
                start: span.start,
                end: span.end,
            });
        }
    }

    pub fn push_text(&mut self, s: impl Into<String>) {
        let s = s.into();
        if !s.is_empty() {
            self.0.push(Piece::Text(s));
        }
    }

    /// Synthesized text that stands for `span` of the source.
    pub fn push_atom(&mut self, text: impl Into<String>, span: Span) {
        self.0.push(Piece::Mapped {
            text: text.into(),
            span,
            kind: Kind::Atom,
            features: None,
        });
    }

    pub fn push_alias(&mut self, text: impl Into<String>, span: Span) {
        self.0.push(Piece::Mapped {
            text: text.into(),
            span,
            kind: Kind::Alias,
            features: None,
        });
    }

    pub fn push(&mut self, other: Code) {
        self.0.extend(other.0);
    }

    pub fn with(mut self, other: Code) -> Self {
        self.push(other);
        self
    }

    pub fn with_text(mut self, s: impl Into<String>) -> Self {
        self.push_text(s);
        self
    }

    /// The same code without the source text inside `spans`.
    pub fn without(self, spans: &[Span]) -> Code {
        if spans.is_empty() {
            return self;
        }
        let mut out = Vec::with_capacity(self.0.len());
        for piece in self.0 {
            match piece {
                Piece::Src { start, end } => {
                    let mut cur = start;
                    let mut cuts: Vec<&Span> = spans
                        .iter()
                        .filter(|s| s.start < end && start < s.end)
                        .collect();
                    cuts.sort_by_key(|s| s.start);
                    for s in cuts {
                        if s.start > cur {
                            out.push(Piece::Src {
                                start: cur,
                                end: s.start,
                            });
                        }
                        cur = cur.max(s.end);
                    }
                    if cur < end {
                        out.push(Piece::Src { start: cur, end });
                    }
                }
                other => out.push(other),
            }
        }
        Code(out)
    }

    /// Synthesized text with no mapping, such as the name of a temporary.
    pub fn synthetic_text(&self) -> Option<String> {
        let mut out = String::new();
        for p in &self.0 {
            match p {
                Piece::Text(t) => out.push_str(t),
                _ => return None,
            }
        }
        Some(out)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The same code without whitespace at its start and end.
    pub fn trimmed(mut self, src: &str) -> Code {
        while let Some(first) = self.0.first_mut() {
            match first {
                Piece::Src { start, end } => {
                    let text = &src[*start as usize..*end as usize];
                    *start += (text.len() - text.trim_start().len()) as u32;
                    if start < end {
                        break;
                    }
                }
                Piece::Text(t) => {
                    *t = t.trim_start().to_string();
                    if !t.is_empty() {
                        break;
                    }
                }
                Piece::Mapped { .. } => break,
            }
            self.0.remove(0);
        }
        while let Some(last) = self.0.last_mut() {
            match last {
                Piece::Src { start, end } => {
                    let text = &src[*start as usize..*end as usize];
                    *end -= (text.len() - text.trim_end().len()) as u32;
                    if start < end {
                        break;
                    }
                }
                Piece::Text(t) => {
                    *t = t.trim_end().to_string();
                    if !t.is_empty() {
                        break;
                    }
                }
                Piece::Mapped { .. } => break,
            }
            self.0.pop();
        }
        self
    }

    /// The text this code renders to.
    pub fn render_text(&self, src: &str) -> String {
        let mut out = String::new();
        for p in &self.0 {
            match p {
                Piece::Src { start, end } => out.push_str(&src[*start as usize..*end as usize]),
                Piece::Text(t) | Piece::Mapped { text: t, .. } => out.push_str(t),
            }
        }
        out
    }

    /// The same text, mapped as a single atom onto `span` and taking part in no editor feature.
    /// Used for checks that must report an error at `span` without duplicating its mapping.
    pub fn as_check_on(&self, src: &str, span: Span) -> Code {
        let mut c = Code::new();
        c.0.push(Piece::Mapped {
            text: self.render_text(src),
            span,
            kind: Kind::Atom,
            features: Some(FEATURES_NONE),
        });
        c
    }

    /// The same text with every mapping removed.
    pub fn unmapped(&self, src: &str) -> Code {
        Code::text(self.render_text(src))
    }

    /// Whether this code is a plain identifier or literal that can be repeated without effects.
    pub fn is_simple(&self, src: &str) -> bool {
        let t = self.render_text(src);
        let t = t.trim();
        !t.is_empty()
            && (t
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '$')
                || (t.starts_with('"') && t.ends_with('"') && !t[1..t.len() - 1].contains('"')))
    }

    pub fn render(&self, src: &str) -> (String, Vec<Mapping>) {
        let mut text = String::new();
        let mut maps: Vec<Mapping> = Vec::new();
        for p in &self.0 {
            let v = text.len() as u32;
            match p {
                Piece::Src { start, end } => {
                    text.push_str(&src[*start as usize..*end as usize]);
                    // Merge with the previous verbatim mapping when both texts continue it.
                    if let Some(last) = maps.last_mut()
                        && last.kind == Kind::Verbatim
                        && last.features.is_none()
                        && last.virtual_start + last.virtual_len == v
                        && last.original_start + last.original_len == *start
                    {
                        last.virtual_len += end - start;
                        last.original_len += end - start;
                        continue;
                    }
                    maps.push(Mapping {
                        virtual_start: v,
                        virtual_len: end - start,
                        original_start: *start,
                        original_len: end - start,
                        kind: Kind::Verbatim,
                        features: None,
                    });
                }
                Piece::Text(t) => text.push_str(t),
                Piece::Mapped {
                    text: t,
                    span,
                    kind,
                    features,
                } => {
                    text.push_str(t);
                    maps.push(Mapping {
                        virtual_start: v,
                        virtual_len: t.len() as u32,
                        original_start: span.start,
                        original_len: span.end - span.start,
                        kind: *kind,
                        features: *features,
                    });
                }
            }
        }
        (text, dedupe_original(maps))
    }
}

/// TypeScript ignores a mapping whose original range overlaps an earlier one; drop such
/// mappings here so that the protocol output is well-formed.
fn dedupe_original(maps: Vec<Mapping>) -> Vec<Mapping> {
    let mut taken: Vec<(u32, u32)> = Vec::new();
    let mut out = Vec::with_capacity(maps.len());
    for m in maps {
        let (a, b) = (m.original_start, m.original_start + m.original_len);
        let overlaps = taken
            .iter()
            .any(|&(x, y)| a < y && x < b || (a == b && a > x && a < y));
        if overlaps {
            continue;
        }
        taken.push((a, b));
        out.push(m);
    }
    out
}

/// Builds a version 3 source map from the span map. Columns are in UTF-16 code units.
pub fn source_map(
    src: &str,
    generated: &str,
    maps: &[Mapping],
    file: &str,
    source: &str,
) -> String {
    let orig_lines = LineIndex::new(src);
    let gen_lines = LineIndex::new(generated);
    // Collect points: (generated offset, original offset), at the start of each mapping and at
    // each generated line start inside a verbatim mapping.
    let mut points: Vec<(u32, u32)> = Vec::new();
    for m in maps {
        points.push((m.virtual_start, m.original_start));
        if m.kind == Kind::Verbatim {
            let seg =
                &generated[m.virtual_start as usize..(m.virtual_start + m.virtual_len) as usize];
            for (i, c) in seg.char_indices() {
                if c == '\n' && i + 1 < seg.len() {
                    let off = i as u32 + 1;
                    points.push((m.virtual_start + off, m.original_start + off));
                }
            }
        }
    }
    points.sort();
    points.dedup();

    let mut out = String::new();
    let mut prev_gen_line = 0;
    let mut prev_gen_col = 0i64;
    let mut prev_src_line = 0i64;
    let mut prev_src_col = 0i64;
    let mut first_in_line = true;
    for (g, o) in points {
        let (gl, gc) = gen_lines.line_col16(generated, g);
        let (ol, oc) = orig_lines.line_col16(src, o);
        while prev_gen_line < gl {
            out.push(';');
            prev_gen_line += 1;
            prev_gen_col = 0;
            first_in_line = true;
        }
        if !first_in_line {
            out.push(',');
        }
        first_in_line = false;
        vlq(&mut out, gc as i64 - prev_gen_col);
        vlq(&mut out, 0);
        vlq(&mut out, ol as i64 - prev_src_line);
        vlq(&mut out, oc as i64 - prev_src_col);
        prev_gen_col = gc as i64;
        prev_src_line = ol as i64;
        prev_src_col = oc as i64;
    }
    format!(
        "{{\"version\":3,\"file\":{},\"sources\":[{}],\"sourcesContent\":[{}],\"names\":[],\"mappings\":\"{}\"}}",
        json_string(file),
        json_string(source),
        json_string(src),
        out
    )
}

struct LineIndex {
    starts: Vec<u32>,
}

impl LineIndex {
    fn new(text: &str) -> Self {
        let mut starts = vec![0];
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' {
                starts.push(i as u32 + 1);
            }
        }
        LineIndex { starts }
    }

    fn line_col16(&self, text: &str, offset: u32) -> (usize, usize) {
        let line = match self.starts.binary_search(&offset) {
            Ok(l) => l,
            Err(l) => l - 1,
        };
        let start = self.starts[line] as usize;
        let col = text[start..offset as usize].encode_utf16().count();
        (line, col)
    }
}

fn vlq(out: &mut String, value: i64) {
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut v = if value < 0 {
        ((-value) << 1) | 1
    } else {
        value << 1
    };
    loop {
        let mut digit = v & 31;
        v >>= 5;
        if v > 0 {
            digit |= 32;
        }
        out.push(CHARS[digit as usize] as char);
        if v == 0 {
            break;
        }
    }
}

pub fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_adjacent_source_pieces() {
        let src = "abcdef";
        let mut c = Code::src(Span::new(0, 2));
        c.push_src(Span::new(2, 4));
        c.push_text("X");
        c.push_src(Span::new(4, 6));
        let (text, maps) = c.render(src);
        assert_eq!(text, "abcdXef");
        assert_eq!(maps.len(), 2);
        assert_eq!(
            (
                maps[0].virtual_len,
                maps[1].virtual_start,
                maps[1].original_start
            ),
            (4, 5, 4)
        );
    }

    #[test]
    fn drops_overlapping_original_ranges() {
        let src = "abc";
        let mut c = Code::src(Span::new(0, 3));
        c.push(Code::src(Span::new(1, 2)).as_check_on(src, Span::new(1, 2)));
        let (_, maps) = c.render(src);
        assert_eq!(maps.len(), 1);
    }

    #[test]
    fn encodes_vlq() {
        let mut s = String::new();
        vlq(&mut s, 0);
        vlq(&mut s, 16);
        vlq(&mut s, -1);
        assert_eq!(s, "AgBD");
    }
}
