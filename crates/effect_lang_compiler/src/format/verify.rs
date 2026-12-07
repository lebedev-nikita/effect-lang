//! The formatter's check of its own result.
//!
//! The printer changes layout, quotes, separators and a few parentheses, and nothing else. A
//! result that differs in more comes from a bug in the printer, and writing it would change the
//! program, so [`super::format`] returns an error instead. The result must parse; its tokens and
//! comments must be those of the source up to the changes the printer makes on purpose; and its
//! syntax tree must have the shape of the source's, which also catches a line break that changes
//! how the newline rules read the code.

use crate::ast::Module;
use crate::diagnostics::RESERVED;
use crate::parser::parse_module;
use crate::scanner::{
    Comments, Token, TokenKind, template_parts, tokenize, tokenize_with_comments,
};

/// The first difference between the source and the result: an offset in the source, and what
/// differs there.
pub(super) struct Difference {
    pub offset: u32,
    pub detail: String,
}

/// Compares the result `out` with the source, given the source's tokens, comments and tree.
pub(super) fn check(
    src: &str,
    tokens: &[Token],
    comments: &Comments,
    module: &Module,
    out: &str,
) -> Result<(), Difference> {
    let (out_tokens, out_comments) = tokenize_with_comments(out).map_err(|d| Difference {
        offset: 0,
        detail: format!("the result does not scan: {}", d.message),
    })?;
    let a = items(src, tokens);
    let b = items(out, &out_tokens);
    let pairs = compare_tokens(src, &a, out, &b)?;
    compare_comments(src, comments, out, &out_comments)?;
    let (out_module, diagnostics) = parse_module(out);
    if let Some(d) = diagnostics.iter().find(|d| d.code != RESERVED) {
        return Err(Difference {
            offset: to_source(&pairs, d.start),
            detail: format!("the result does not parse: {}", d.message),
        });
    }
    compare_trees(module, &out_module)
}

// -------------------------------------------------------------------- tokens

/// A token, a piece of the text of a template literal outside `${…}`, which is compared byte for
/// byte, or a comment inside `${…}`, which the comments of the file do not include. The
/// expressions inside `${…}` are compared as tokens.
#[derive(Clone, Copy)]
struct Item {
    chunk: bool,
    comment: bool,
    kind: TokenKind,
    start: u32,
    end: u32,
    /// A line break comes before it.
    nl: bool,
}

impl Item {
    fn text(self, src: &str) -> &str {
        &src[self.start as usize..self.end as usize]
    }
}

fn items(src: &str, tokens: &[Token]) -> Vec<Item> {
    let mut out = Vec::with_capacity(tokens.len());
    for t in tokens {
        push_token(src, t, &mut out);
    }
    out
}

fn push_token(src: &str, t: &Token, out: &mut Vec<Item>) {
    let item = |chunk, start, end, nl| Item {
        chunk,
        comment: false,
        kind: t.kind,
        start,
        end,
        nl,
    };
    match t.kind {
        TokenKind::Eof => {}
        TokenKind::Template => {
            let (start, end) = (t.start as usize, t.end as usize);
            let parts = template_parts(src, start, end).unwrap_or_default();
            let mut from = start;
            for (dollar, expr_start, close) in parts {
                out.push(item(
                    true,
                    from as u32,
                    (dollar + 2) as u32,
                    t.nl && from == start,
                ));
                if let Ok(inner) = tokenize(src, expr_start, close) {
                    let mut at = expr_start;
                    for t in &inner {
                        push_comments(src, at, t.start as usize, out);
                        push_token(src, t, out);
                        at = t.end as usize;
                    }
                }
                from = close;
            }
            out.push(item(true, from as u32, end as u32, t.nl && from == start));
        }
        _ => out.push(item(false, t.start, t.end, t.nl)),
    }
}

/// The comments in `src[from..to]`, a gap between two tokens.
fn push_comments(src: &str, from: usize, to: usize, out: &mut Vec<Item>) {
    let mut i = from;
    while i < to {
        let rest = &src[i..to];
        let end = if rest.starts_with("//") {
            i + rest.find('\n').unwrap_or(rest.len())
        } else if rest.starts_with("/*") {
            i + rest.find("*/").map_or(rest.len(), |k| k + 2)
        } else {
            i += rest.chars().next().map_or(1, char::len_utf8);
            continue;
        };
        out.push(Item {
            chunk: false,
            comment: true,
            kind: TokenKind::Punct,
            start: i as u32,
            end: end as u32,
            nl: false,
        });
        i = end;
    }
}

fn is_separator(src: &str, x: Item) -> bool {
    !x.chunk && !x.comment && matches!(x.text(src), "," | ";")
}

/// Whether a separator may be missing before `x`: at a line break, before a closing bracket, or
/// at the end. Statements, the members of a broken type and trailing commas end there.
fn ends_here(src: &str, x: Option<&Item>) -> bool {
    match x {
        None => true,
        Some(x) => {
            x.nl || x.chunk
                || x.kind == TokenKind::Punct && matches!(x.text(src), ")" | "]" | "}" | ">")
        }
    }
}

/// A `|` before the first member of a union type, which the printer adds or keeps.
fn leading_bar(src: &str, items: &[Item], k: usize) -> bool {
    items[k].kind == TokenKind::Punct
        && items[k].text(src) == "|"
        && k > 0
        && matches!(
            items[k - 1].text(src),
            "=" | "(" | "<" | ":" | "[" | "," | "=>"
        )
}

fn same(a_src: &str, x: Item, b_src: &str, y: Item) -> bool {
    if x.chunk != y.chunk || x.comment != y.comment || x.kind != y.kind {
        return false;
    }
    let (s, t) = (x.text(a_src), y.text(b_src));
    if x.comment {
        return s.lines().map(str::trim).eq(t.lines().map(str::trim));
    }
    if !x.chunk && x.kind == TokenKind::String {
        return string_value(s) == string_value(t);
    }
    s == t
}

/// The text of a string literal without its quotes, with escaped quotes unescaped: the printer
/// changes the quotes.
fn string_value(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw[1..raw.len() - 1].chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some(q @ ('"' | '\'')) => out.push(q),
                Some(n) => {
                    out.push('\\');
                    out.push(n);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Parentheses the printer adds at `b[j]`: around a broken `return` or `throw` value, around a
/// conditional after `=>`, and around the single parameter of an arrow function, `x =>`.
fn added_paren(a_src: &str, a: &[Item], i: usize, b_src: &str, b: &[Item], j: usize) -> bool {
    let text = |k: usize| b.get(k).map_or("", |y| y.text(b_src));
    if text(j) != "(" {
        return false;
    }
    if j > 0 && matches!(text(j - 1), "return" | "throw" | "=>") {
        return true;
    }
    b.get(j + 1).is_some_and(|y| y.kind == TokenKind::Ident)
        && text(j + 2) == ")"
        && text(j + 3) == "=>"
        && a.get(i).is_some_and(|x| same(a_src, *x, b_src, b[j + 1]))
        && a.get(i + 1).is_some_and(|x| x.text(a_src) == "=>")
}

/// Walks both token lists. Returns the offsets of the tokens that matched, in the source and in
/// the result.
fn compare_tokens(
    a_src: &str,
    a: &[Item],
    b_src: &str,
    b: &[Item],
) -> Result<Vec<(u32, u32)>, Difference> {
    let mut pairs = Vec::with_capacity(a.len());
    let (mut i, mut j) = (0, 0);
    // For each open parenthesis of the result, whether the printer added it.
    let mut parens: Vec<bool> = Vec::new();
    loop {
        let (x, y) = (a.get(i).copied(), b.get(j).copied());
        match (x, y) {
            (None, None) => return Ok(pairs),
            (Some(x), Some(y)) if same(a_src, x, b_src, y) => {
                if !y.chunk && y.kind == TokenKind::Punct {
                    match y.text(b_src) {
                        "(" => parens.push(false),
                        ")" => {
                            parens.pop();
                        }
                        _ => {}
                    }
                }
                pairs.push((x.start, y.start));
                i += 1;
                j += 1;
                continue;
            }
            (Some(x), Some(y)) if is_separator(a_src, x) && is_separator(b_src, y) => {
                i += 1;
                j += 1;
                continue;
            }
            _ => {}
        }
        if x.is_some_and(|x| is_separator(a_src, x)) && ends_here(b_src, y.as_ref()) {
            i += 1;
        } else if y.is_some_and(|y| is_separator(b_src, y)) && ends_here(a_src, x.as_ref()) {
            j += 1;
        } else if x.is_some() && leading_bar(a_src, a, i) {
            i += 1;
        } else if y.is_some() && leading_bar(b_src, b, j) {
            j += 1;
        } else if added_paren(a_src, a, i, b_src, b, j) {
            parens.push(true);
            j += 1;
        } else if y.is_some_and(|y| y.text(b_src) == ")") && parens.last() == Some(&true) {
            parens.pop();
            j += 1;
        } else {
            let shown = |src: &str, z: Option<Item>| match z {
                Some(z) => format!("`{}`", abbreviate(z.text(src))),
                None => "nothing".to_string(),
            };
            return Err(Difference {
                offset: x.map_or(a_src.len() as u32, |x| x.start),
                detail: format!(
                    "the source has {} where the result has {}",
                    shown(a_src, x),
                    shown(b_src, y)
                ),
            });
        }
    }
}

fn abbreviate(text: &str) -> String {
    let first = text.lines().next().unwrap_or("");
    if first.chars().count() > 40 || first.len() < text.len() {
        format!("{}…", first.chars().take(40).collect::<String>())
    } else {
        first.to_string()
    }
}

/// The source offset of the matched token at or before the offset `at` of the result.
fn to_source(pairs: &[(u32, u32)], at: u32) -> u32 {
    let k = pairs.partition_point(|&(_, b)| b <= at);
    if k == 0 { 0 } else { pairs[k - 1].0 }
}

// -------------------------------------------------------------------- comments

/// The lines of a comment without the indentation the printer changes.
fn comment_lines(src: &str, c: (u32, u32)) -> impl Iterator<Item = &str> {
    src[c.0 as usize..c.1 as usize].lines().map(str::trim)
}

fn compare_comments(
    a_src: &str,
    a: &Comments,
    b_src: &str,
    b: &Comments,
) -> Result<(), Difference> {
    for (k, &c) in a.iter().enumerate() {
        let kept = b
            .get(k)
            .is_some_and(|&d| comment_lines(a_src, c).eq(comment_lines(b_src, d)));
        if !kept {
            return Err(Difference {
                offset: c.0,
                detail: format!(
                    "the comment `{}` is not kept",
                    abbreviate(&a_src[c.0 as usize..c.1 as usize])
                ),
            });
        }
    }
    if a.len() < b.len() {
        return Err(Difference {
            offset: a_src.len() as u32,
            detail: "the result has a comment that the source does not".into(),
        });
    }
    Ok(())
}

// -------------------------------------------------------------------- trees

fn compare_trees(a: &Module, b: &Module) -> Result<(), Difference> {
    let (a_shape, marks) = shape(&format!("{a:?}"));
    let (b_shape, _) = shape(&format!("{b:?}"));
    if a_shape == b_shape {
        return Ok(());
    }
    let at = a_shape
        .bytes()
        .zip(b_shape.bytes())
        .take_while(|(x, y)| x == y)
        .count();
    // The end of the last node before the difference.
    let k = marks.partition_point(|&(pos, _)| pos <= at);
    Err(Difference {
        offset: if k == 0 { 0 } else { marks[k - 1].1 },
        detail: "the syntax tree of the result differs right after this point".into(),
    })
}

/// The `Debug` text of a syntax tree without its spans and without parenthesized expressions,
/// which the printer adds around some values; and, for each span left out, its position in the
/// text and its end in the source.
fn shape(dbg: &str) -> (String, Vec<(usize, u32)>) {
    const SPAN: &str = "Span { start: ";
    const PAREN: &str = "Expr { kind: Paren(";
    let mut out = String::with_capacity(dbg.len() / 2);
    let mut marks = Vec::new();
    // The depth of brackets inside each `Paren(` left out.
    let mut parens: Vec<usize> = Vec::new();
    let mut depth = 0usize;
    let bytes = dbg.as_bytes();
    let mut i = 0;
    let mut copied = 0;
    while i < bytes.len() {
        let c = bytes[i];
        match c {
            b'S' if dbg[i..].starts_with(SPAN) => {
                out.push_str(&dbg[copied..i]);
                let close = i + dbg[i..].find(" }").unwrap_or(dbg.len() - i);
                let end = dbg[i + SPAN.len()..close]
                    .rsplit(' ')
                    .next()
                    .and_then(|n| n.parse().ok())
                    .unwrap_or(0);
                marks.push((out.len(), end));
                out.push('_');
                i = close + 2;
                copied = i;
            }
            b'E' if dbg[i..].starts_with(PAREN) => {
                out.push_str(&dbg[copied..i]);
                depth += 2;
                parens.push(depth);
                i += PAREN.len();
                copied = i;
            }
            b'(' | b'{' | b'[' => {
                depth += 1;
                i += 1;
            }
            b')' if parens.last() == Some(&depth) => {
                // `), span: Span { start: …, end: … } }` ends the parenthesized expression.
                out.push_str(&dbg[copied..i]);
                parens.pop();
                depth -= 2;
                let span_end = i + dbg[i..].find(" }").map_or(dbg.len() - i, |k| k + 2);
                i = span_end
                    + dbg[span_end..]
                        .find(" }")
                        .map_or(dbg.len() - span_end, |k| k + 2);
                copied = i;
            }
            b')' | b'}' | b']' => {
                depth = depth.saturating_sub(1);
                i += 1;
            }
            _ => i += 1,
        }
    }
    out.push_str(&dbg[copied..]);
    (out, marks)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, out: &str) -> Result<(), Difference> {
        let (module, _) = parse_module(src);
        let (tokens, comments) = tokenize_with_comments(src).unwrap();
        check(src, &tokens, &comments, &module, out)
    }

    fn difference(src: &str, out: &str) -> (String, String) {
        let d = run(src, out).err().expect("a difference");
        (src[d.offset as usize..].chars().take(8).collect(), d.detail)
    }

    #[test]
    fn accepts_what_the_printer_changes_on_purpose() {
        let ok = [
            ("const a = 'x';  f(a,b,)", "const a = \"x\"\nf(a, b)\n"),
            ("const s = 'it\\'s'", "const s = \"it's\"\n"),
            (
                "type T = { a: string, b: number }",
                "type T = { a: string; b: number }\n",
            ),
            (
                "type T = {\n  a: string\n  b: number\n}",
                "type T = { a: string; b: number }\n",
            ),
            ("type U = | 'a' | 'b'", "type U = \"a\" | \"b\"\n"),
            ("type U = 'a' | 'b'", "type U =\n  | \"a\"\n  | \"b\"\n"),
            (
                "fn f() { return a + b }",
                "fn f() {\n  return (\n    a + b\n  )\n}\n",
            ),
            ("const f = x => x ? 1 : 2", "const f = (x) => (x ? 1 : 2)\n"),
            ("const t = `a ${ f(x,) } b`", "const t = `a ${f(x)} b`\n"),
            (
                "const t = `a ${ /* c */ x }`",
                "const t = `a ${ /* c */ x }`\n",
            ),
            ("a(); /* c */ b()", "a()\n/* c */ b()\n"),
        ];
        for (src, out) in ok {
            assert!(
                run(src, out).is_ok(),
                "{src:?} -> {out:?}: {:?}",
                run(src, out).err().map(|d| d.detail)
            );
        }
    }

    #[test]
    fn rejects_lost_or_changed_code() {
        // The bug this check was written for: a hugged `fn` lost its `.pipe(…)`.
        let src = "it.effect(\"x\", fn () {\n  Effect.void!\n}.pipe(Effect.provide(live)))\n";
        let out = "it.effect(\"x\", fn () {\n  Effect.void!\n})\n";
        let (at, detail) = difference(src, out);
        assert_eq!(at, ".pipe(Ef");
        assert_eq!(detail, "the source has `.` where the result has `)`");
        // A string, a template's text, a comment, and parentheses that group.
        assert!(run("f('a')", "f(\"b\")\n").is_err());
        assert!(run("const t = `a ${x}`", "const t = `a  ${x}`\n").is_err());
        assert!(run("a() // one\n", "a() // two\n").is_err());
        assert!(run("a() // one\n", "a()\n").is_err());
        assert!(run("const t = `a ${ /* c */ x }`", "const t = `a ${x}`\n").is_err());
        assert!(run("const x = a * (b + c)", "const x = a * b + c\n").is_err());
        // A line break that the newline rules read differently: `.B()` would start a variant.
        let (_, detail) = difference("const x = a.B()", "const x = a\n  .B()\n");
        assert!(detail.contains("syntax tree"), "{detail}");
        // A hole of an array.
        assert!(run("const a = [x, , y]", "const a = [x, y]\n").is_err());
    }
}
