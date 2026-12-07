//! Splits source text into tokens.
//!
//! The scanner keeps every `>` as a separate token so that the parser can close nested type
//! argument lists; it joins adjacent `>` tokens into shift and comparison operators itself.

use crate::diagnostics::{Diagnostic, PResult, SYNTAX};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Ident,
    Number,
    String,
    Template,
    Regex,
    Punct,
    Eof,
}

#[derive(Debug, Clone, Copy)]
pub struct Token {
    pub kind: TokenKind,
    pub start: u32,
    pub end: u32,
    /// A line break separates this token from the previous one.
    pub nl: bool,
}

const PUNCTUATORS: &[&str] = &[
    "===", "!==", "...", "**=", "<<=", "&&=", "||=", "??=", "=>", "==", "!=", "**", "++", "--",
    "+=", "-=", "*=", "/=", "%=", "<<", "<=", "&&", "||", "??", "?.", "&=", "|=", "^=", "{", "}",
    "(", ")", "[", "]", ";", ",", "<", ">", "+", "-", "*", "/", "%", "&", "|", "^", "!", "~", "?",
    ":", "=", ".", "@", "#",
];

/// Words after which a `/` starts a regular expression rather than a division.
const REGEX_AFTER_WORD: &[&str] = &[
    "return",
    "typeof",
    "instanceof",
    "in",
    "of",
    "new",
    "delete",
    "void",
    "throw",
    "case",
    "do",
    "else",
    "await",
    "try",
    "is",
    "not",
    "defer",
    "release",
];

fn is_ident_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_' || c == b'$' || c >= 0x80
}

fn is_ident_part(c: u8) -> bool {
    is_ident_start(c) || c.is_ascii_digit()
}

pub struct Scanner<'a> {
    src: &'a [u8],
    pos: usize,
    end: usize,
}

impl<'a> Scanner<'a> {
    fn at(&self, i: usize) -> u8 {
        if i < self.end { self.src[i] } else { 0 }
    }

    fn err(&self, message: impl Into<String>, start: usize, end: usize) -> Diagnostic {
        Diagnostic::new(SYNTAX, message, start as u32, end as u32)
    }

    fn skip_string(&self, pos: usize) -> PResult<usize> {
        let quote = self.at(pos);
        let mut i = pos + 1;
        while i < self.end {
            match self.at(i) {
                b'\\' => i += 2,
                b'\n' => break,
                c if c == quote => return Ok(i + 1),
                _ => i += 1,
            }
        }
        Err(self.err("Unterminated string literal", pos, i.min(self.end)))
    }

    fn skip_comment(&self, pos: usize) -> PResult<Option<usize>> {
        if self.at(pos) != b'/' {
            return Ok(None);
        }
        match self.at(pos + 1) {
            b'/' => {
                let mut i = pos + 2;
                while i < self.end && self.at(i) != b'\n' {
                    i += 1;
                }
                Ok(Some(i))
            }
            b'*' => {
                let mut i = pos + 2;
                while i + 1 < self.end {
                    if self.at(i) == b'*' && self.at(i + 1) == b'/' {
                        return Ok(Some(i + 2));
                    }
                    i += 1;
                }
                Err(self.err("Unterminated comment", pos, pos + 2))
            }
            _ => Ok(None),
        }
    }

    /// Returns the index just past the template literal that starts at `pos`.
    fn skip_template(&self, pos: usize) -> PResult<usize> {
        let mut i = pos + 1;
        while i < self.end {
            match self.at(i) {
                b'\\' => i += 2,
                b'`' => return Ok(i + 1),
                b'$' if self.at(i + 1) == b'{' => {
                    let close = self.skip_braces(i + 2)?;
                    i = close + 1;
                }
                _ => i += 1,
            }
        }
        Err(self.err("Unterminated template literal", pos, pos + 1))
    }

    /// Given the index just past a `{`, returns the index of its matching `}`.
    fn skip_braces(&self, pos: usize) -> PResult<usize> {
        let mut depth = 0usize;
        let mut i = pos;
        while i < self.end {
            let c = self.at(i);
            if c == b'"' || c == b'\'' {
                i = self.skip_string(i)?;
            } else if c == b'`' {
                i = self.skip_template(i)?;
            } else if let Some(end) = self.skip_comment(i)? {
                i = end;
            } else if c == b'{' {
                depth += 1;
                i += 1;
            } else if c == b'}' {
                if depth == 0 {
                    return Ok(i);
                }
                depth -= 1;
                i += 1;
            } else {
                i += 1;
            }
        }
        Err(self.err(
            "Unterminated template expression",
            pos.saturating_sub(2),
            pos,
        ))
    }

    fn skip_regex(&self, pos: usize) -> PResult<usize> {
        let mut i = pos + 1;
        let mut in_class = false;
        while i < self.end {
            match self.at(i) {
                b'\n' => break,
                b'\\' => {
                    i += 2;
                    continue;
                }
                b'[' => in_class = true,
                b']' => in_class = false,
                b'/' if !in_class => {
                    i += 1;
                    while i < self.end && is_ident_part(self.at(i)) {
                        i += 1;
                    }
                    return Ok(i);
                }
                _ => {}
            }
            i += 1;
        }
        Err(self.err("Unterminated regular expression", pos, pos + 1))
    }

    fn skip_number(&self, pos: usize) -> usize {
        let mut i = pos;
        let hex =
            self.at(i) == b'0' && matches!(self.at(i + 1), b'x' | b'X' | b'o' | b'O' | b'b' | b'B');
        if hex {
            i += 2;
            while self.at(i).is_ascii_hexdigit() || self.at(i) == b'_' {
                i += 1;
            }
        } else {
            while self.at(i).is_ascii_digit() || self.at(i) == b'_' {
                i += 1;
            }
            if self.at(i) == b'.' && self.at(i + 1).is_ascii_digit() {
                i += 1;
                while self.at(i).is_ascii_digit() || self.at(i) == b'_' {
                    i += 1;
                }
            }
            if matches!(self.at(i), b'e' | b'E')
                && (self.at(i + 1).is_ascii_digit() || matches!(self.at(i + 1), b'+' | b'-'))
            {
                i += 2;
                while self.at(i).is_ascii_digit() {
                    i += 1;
                }
            }
        }
        if self.at(i) == b'n' {
            i += 1;
        }
        i
    }
}

/// Splits `src[from..to]` into tokens. The result always ends with an `Eof` token.
pub fn tokenize(src: &str, from: usize, to: usize) -> PResult<Vec<Token>> {
    scan(src, from, to, None)
}

/// Comments as `(start, end)` offsets.
pub type Comments = Vec<(u32, u32)>;

/// Like [`tokenize`] for the whole source, and also returns the comments.
pub fn tokenize_with_comments(src: &str) -> PResult<(Vec<Token>, Comments)> {
    let mut comments = Vec::new();
    let tokens = scan(src, 0, src.len(), Some(&mut comments))?;
    Ok((tokens, comments))
}

fn scan(
    src: &str,
    from: usize,
    to: usize,
    mut comments: Option<&mut Vec<(u32, u32)>>,
) -> PResult<Vec<Token>> {
    let s = Scanner {
        src: src.as_bytes(),
        pos: from,
        end: to,
    };
    let mut tokens: Vec<Token> = Vec::new();
    let mut i = s.pos;
    let mut nl = false;
    let text = |t: &Token| &src[t.start as usize..t.end as usize];

    while i < s.end {
        let c = s.at(i);
        if c == b'\n' {
            nl = true;
            i += 1;
            continue;
        }
        if c == b' ' || c == b'\t' || c == b'\r' {
            i += 1;
            continue;
        }
        // A byte order mark.
        if src.as_bytes()[i..].starts_with("\u{feff}".as_bytes()) {
            i += 3;
            continue;
        }
        if let Some(end) = s.skip_comment(i)? {
            if src[i..end].contains('\n') {
                nl = true;
            }
            if let Some(c) = comments.as_deref_mut() {
                c.push((i as u32, end as u32));
            }
            i = end;
            continue;
        }
        let (kind, end) = if is_ident_start(c) {
            let mut end = i + 1;
            while end < s.end && is_ident_part(s.at(end)) {
                end += 1;
            }
            (TokenKind::Ident, end)
        } else if c.is_ascii_digit() || (c == b'.' && s.at(i + 1).is_ascii_digit()) {
            (TokenKind::Number, s.skip_number(i))
        } else if c == b'"' || c == b'\'' {
            (TokenKind::String, s.skip_string(i)?)
        } else if c == b'`' {
            (TokenKind::Template, s.skip_template(i)?)
        } else if c == b'/' && regex_allowed(&tokens, src) {
            (TokenKind::Regex, s.skip_regex(i)?)
        } else {
            let rest = &src[i..s.end];
            let Some(p) = PUNCTUATORS.iter().find(|p| rest.starts_with(**p)) else {
                return Err(s.err(
                    format!("Unexpected character '{}'", &src[i..i + utf8_len(c)]),
                    i,
                    i + 1,
                ));
            };
            // `?.5` is `?` followed by a number, not optional chaining.
            if *p == "?." && s.at(i + 2).is_ascii_digit() {
                (TokenKind::Punct, i + 1)
            } else {
                (TokenKind::Punct, i + p.len())
            }
        };
        tokens.push(Token {
            kind,
            start: i as u32,
            end: end as u32,
            nl,
        });
        nl = false;
        i = end;
    }
    let _ = text;
    tokens.push(Token {
        kind: TokenKind::Eof,
        start: s.end as u32,
        end: s.end as u32,
        nl,
    });
    Ok(tokens)
}

/// The ranges of the expressions inside `${…}` of the template literal `src[start..end]`, as
/// `(dollar, expr_start, expr_end)` where `expr_end` is the index of the closing `}`.
pub fn template_parts(src: &str, start: usize, end: usize) -> PResult<Vec<(usize, usize, usize)>> {
    let s = Scanner {
        src: src.as_bytes(),
        pos: start,
        end,
    };
    let mut parts = Vec::new();
    let mut i = start + 1;
    while i < end {
        match s.at(i) {
            b'\\' => i += 2,
            b'$' if s.at(i + 1) == b'{' => {
                let close = s.skip_braces(i + 2)?;
                parts.push((i, i + 2, close));
                i = close + 1;
            }
            _ => i += 1,
        }
    }
    Ok(parts)
}

/// The spans of the `==` and `!=` operators in `tokens`, and in the `${…}` of the template literals
/// among them, as `(start, end)` offsets: TypeScript's loose equality, which the language rejects.
pub fn loose_equalities(src: &str, tokens: &[Token]) -> PResult<Vec<(u32, u32)>> {
    let mut spans = Vec::new();
    for t in tokens {
        let text = &src[t.start as usize..t.end as usize];
        match t.kind {
            TokenKind::Punct if matches!(text, "==" | "!=") => spans.push((t.start, t.end)),
            TokenKind::Template => {
                for (_, a, b) in template_parts(src, t.start as usize, t.end as usize)? {
                    spans.extend(loose_equalities(src, &tokenize(src, a, b)?)?);
                }
            }
            _ => {}
        }
    }
    Ok(spans)
}

fn utf8_len(first: u8) -> usize {
    match first {
        0..0x80 => 1,
        0xC0..0xE0 => 2,
        0xE0..0xF0 => 3,
        _ => 4,
    }
}

fn regex_allowed(tokens: &[Token], src: &str) -> bool {
    let Some(prev) = tokens.last() else {
        return true;
    };
    let text = &src[prev.start as usize..prev.end as usize];
    // A `!` right after the end of an operand is the postfix `!` that runs an effect, so a `/`
    // after it divides: `total()! / count()!`.
    if text == "!" && !prev.nl && tokens.len() >= 2 {
        let before = tokens[tokens.len() - 2];
        let b = &src[before.start as usize..before.end as usize];
        let ends_operand = match before.kind {
            TokenKind::Punct => matches!(b, ")" | "]" | "}" | "!"),
            TokenKind::Ident => !REGEX_AFTER_WORD.contains(&b),
            _ => true,
        };
        if ends_operand && before.end == prev.start {
            return false;
        }
    }
    match prev.kind {
        TokenKind::Punct => !matches!(text, ")" | "]" | "}"),
        TokenKind::Ident => REGEX_AFTER_WORD.contains(&text),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str) -> Vec<String> {
        tokenize(src, 0, src.len())
            .unwrap()
            .iter()
            .filter(|t| t.kind != TokenKind::Eof)
            .map(|t| src[t.start as usize..t.end as usize].to_string())
            .collect()
    }

    #[test]
    fn division_after_a_run() {
        assert_eq!(
            texts("a()! / b()!"),
            vec!["a", "(", ")", "!", "/", "b", "(", ")", "!"]
        );
        assert_eq!(texts("n! / 2 / 5"), vec!["n", "!", "/", "2", "/", "5"]);
        assert_eq!(texts("x = !/a/.test(s)")[3], "/a/");
    }

    #[test]
    fn splits_greater_than_and_keeps_strings() {
        assert_eq!(texts("a >>= b"), vec!["a", ">", ">", "=", "b"]);
        assert_eq!(
            texts(r#"f("a\"b") != x"#),
            vec!["f", "(", r#""a\"b""#, ")", "!=", "x"]
        );
    }

    #[test]
    fn templates_and_regexes() {
        assert_eq!(texts("`a ${b + `c`} d`"), vec!["`a ${b + `c`} d`"]);
        assert_eq!(texts("x = /a[/]b/g"), vec!["x", "=", "/a[/]b/g"]);
        assert_eq!(texts("a / b"), vec!["a", "/", "b"]);
    }

    #[test]
    fn strict_equality_is_one_token() {
        assert_eq!(
            texts("a === b !== c == d != e"),
            vec!["a", "===", "b", "!==", "c", "==", "d", "!=", "e"]
        );
        assert_eq!(texts("x!==y"), vec!["x", "!==", "y"]);
    }

    #[test]
    fn finds_loose_equalities_in_code_and_template_expressions() {
        let src = "a == b // c == d\n\"e != f\" != `g == ${h != `${i == j}`} /k==l/`";
        let toks = tokenize(src, 0, src.len()).unwrap();
        let found: Vec<&str> = loose_equalities(src, &toks)
            .unwrap()
            .iter()
            .map(|&(a, b)| &src[a as usize..b as usize])
            .collect();
        assert_eq!(found, vec!["==", "!=", "!=", "=="]);
    }

    #[test]
    fn marks_newlines() {
        let t = tokenize("a\n// c\nb", 0, 8).unwrap();
        assert!(!t[0].nl);
        assert!(t[1].nl);
    }
}
