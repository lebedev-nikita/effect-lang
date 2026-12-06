//! A whitespace-only formatter.
//!
//! It indents each line by the depth of the brackets around it, adds one level to lines that
//! continue an expression, removes trailing whitespace and runs of blank lines, and ends the
//! file with one newline. It never moves a line break, so it cannot change what the code means;
//! text inside template literals and block comments is left as written.

use crate::diagnostics::Diagnostic;
use crate::scanner::{TokenKind, tokenize};

const INDENT: &str = "  ";

pub fn format(src: &str) -> Result<String, Diagnostic> {
    let tokens = tokenize(src, 0, src.len())?;
    let line_starts: Vec<usize> = std::iter::once(0)
        .chain(src.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    let line_of = |offset: usize| match line_starts.binary_search(&offset) {
        Ok(l) => l,
        Err(l) => l - 1,
    };
    let lines = line_starts.len();

    // Lines whose start is inside a template literal or a block comment keep their text, and
    // lines whose end is inside one keep their trailing whitespace.
    let mut keep_start = vec![false; lines];
    let mut keep_end = vec![false; lines];
    let mut protect = |from: usize, to: usize| {
        let (a, b) = (line_of(from), line_of(to.saturating_sub(1).max(from)));
        for l in a..b {
            keep_end[l] = true;
            keep_start[l + 1] = true;
        }
    };
    let mut prev_end = 0usize;
    for t in &tokens {
        let gap = &src[prev_end..t.start as usize];
        let mut i = 0;
        while let Some(open) = gap[i..].find("/*") {
            let start = prev_end + i + open;
            let close = src[start + 2..]
                .find("*/")
                .map(|c| start + 2 + c + 2)
                .unwrap_or(src.len());
            protect(start, close);
            i = close - prev_end;
            if i >= gap.len() {
                break;
            }
        }
        if t.kind == TokenKind::Template {
            protect(t.start as usize, t.end as usize);
        }
        prev_end = t.end as usize;
    }

    // For each line: the bracket depth at its start and end, the closing brackets it starts
    // with, and its first token.
    let mut depth_at = vec![0i32; lines];
    let mut depth_end = vec![0i32; lines];
    let mut lead_close = vec![0i32; lines];
    let mut first_tok: Vec<Option<usize>> = vec![None; lines];
    let mut last_tok: Vec<Option<usize>> = vec![None; lines];
    let mut depth = 0i32;
    let mut line = 0usize;
    let mut leading = true;
    for (i, t) in tokens.iter().enumerate() {
        if t.kind == TokenKind::Eof {
            break;
        }
        let l = line_of(t.start as usize);
        while line < l {
            depth_end[line] = depth;
            line += 1;
            depth_at[line] = depth;
            leading = true;
        }
        if first_tok[l].is_none() {
            first_tok[l] = Some(i);
        }
        last_tok[line_of((t.end as usize).saturating_sub(1).max(t.start as usize))] = Some(i);
        let text = &src[t.start as usize..t.end as usize];
        let closer = t.kind == TokenKind::Punct && matches!(text, "}" | ")" | "]");
        if closer && leading {
            lead_close[l] += 1;
        } else {
            leading = false;
        }
        if t.kind == TokenKind::Punct {
            match text {
                "{" | "(" | "[" => depth += 1,
                "}" | ")" | "]" => depth = (depth - 1).max(0),
                _ => {}
            }
        }
    }
    depth_end[line] = depth;
    while line + 1 < lines {
        line += 1;
        depth_at[line] = depth;
        depth_end[line] = depth;
    }

    // A line that leaves brackets open indents the lines inside them by one level, however many
    // brackets it opens. A line that starts by closing them goes back to the opener's level.
    struct Level {
        depth: i32,
        opener: i32,
        child: i32,
    }
    let mut stack: Vec<Level> = Vec::new();
    let mut indent_of = vec![0i32; lines];
    for l in 0..lines {
        let effective = depth_at[l] - lead_close[l];
        let mut popped = None;
        while stack.last().is_some_and(|lv| lv.depth >= effective) {
            popped = stack.pop().map(|lv| lv.opener);
        }
        let base = stack.last().map(|lv| lv.child).unwrap_or(0);
        // The previous line ends with an operator, so this one continues it.
        let after_operator = l > 0
            && depth_end[l - 1] == depth_at[l]
            && last_tok[l - 1].is_some_and(|i| {
                let t = tokens[i];
                t.kind == TokenKind::Punct
                    && matches!(
                        &src[t.start as usize..t.end as usize],
                        "=>" | "="
                            | "+"
                            | "-"
                            | "*"
                            | "/"
                            | "%"
                            | "&&"
                            | "||"
                            | "??"
                            | "=="
                            | "!="
                            | "<"
                            | ">"
                            | "|"
                            | "&"
                            | "?"
                            | ":"
                            | "**"
                            | "<="
                    )
            });
        // The line starts with an operator, as the parser's newline rules allow.
        let continues = after_operator
            || first_tok[l].is_some_and(|i| {
                let t = tokens[i];
                let text = &src[t.start as usize..t.end as usize];
                match t.kind {
                    TokenKind::Ident => matches!(text, "in" | "instanceof"),
                    TokenKind::Punct => match text {
                        "." => !tokens.get(i + 1).is_some_and(|n| {
                            n.kind == TokenKind::Ident
                                && src.as_bytes()[n.start as usize].is_ascii_uppercase()
                        }),
                        "!" | "~" | "++" | "--" | "(" | "[" | "{" | "}" | ")" | "]" | ";" | ","
                        | "@" | "#" | "..." => false,
                        _ => true,
                    },
                    _ => false,
                }
            });
        let indent = match popped {
            Some(opener) if lead_close[l] > 0 => opener,
            _ => base + i32::from(continues),
        };
        indent_of[l] = indent;
        if depth_end[l] > effective {
            stack.push(Level {
                depth: effective,
                opener: indent,
                child: indent + 1,
            });
        }
    }

    let mut out = String::with_capacity(src.len());
    let mut blank_run = 0;
    for l in 0..lines {
        let start = line_starts[l];
        let end = if l + 1 < lines {
            line_starts[l + 1] - 1
        } else {
            src.len()
        };
        let raw = &src[start..end];
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        if keep_start[l] {
            out.push_str(if keep_end[l] { raw } else { raw.trim_end() });
            out.push('\n');
            blank_run = 0;
            continue;
        }
        let content = raw.trim();
        if content.is_empty() {
            blank_run += 1;
            if blank_run == 1 && !out.is_empty() {
                out.push('\n');
            }
            continue;
        }
        blank_run = 0;
        let level = indent_of[l];
        for _ in 0..level.max(0) {
            out.push_str(INDENT);
        }
        out.push_str(if keep_end[l] {
            raw.trim_start()
        } else {
            content
        });
        out.push('\n');
    }
    while out.ends_with("\n\n") {
        out.pop();
    }
    if out.is_empty() {
        return Ok(out);
    }
    if !out.ends_with('\n') {
        out.push('\n');
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::format;

    #[test]
    fn indents_by_brackets_and_continuations() {
        let src = "fn f(x: number) {\nconst y = g(x)\n.pipe(h)!\n    if (y > 0) {\n  y\n      }\n}\n\n\n\nconst z = 1   \n";
        let want = "fn f(x: number) {\n  const y = g(x)\n    .pipe(h)!\n  if (y > 0) {\n    y\n  }\n}\n\nconst z = 1\n";
        assert_eq!(format(src).unwrap(), want);
    }

    #[test]
    fn keeps_template_and_comment_text() {
        let src = "const t = `a  \n   b`\n/*\n   keep\n*/\n  x()\n";
        let want = "const t = `a  \n   b`\n/*\n   keep\n*/\nx()\n";
        assert_eq!(format(src).unwrap(), want);
    }

    #[test]
    fn leading_variant_is_not_a_continuation() {
        let src = "fn f() {\nlog()!\n.Pending()\n}\n";
        assert_eq!(
            format(src).unwrap(),
            "fn f() {\n  log()!\n  .Pending()\n}\n"
        );
    }

    #[test]
    fn is_idempotent_on_fixtures() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures");
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "effect") {
                let src = std::fs::read_to_string(&path).unwrap();
                let once = format(&src).unwrap();
                assert_eq!(format(&once).unwrap(), once, "{}", path.display());
            }
        }
    }
}

#[cfg(test)]
mod meaning {
    use super::format;
    use crate::{Options, compile};

    /// Formatting changes only whitespace, so the generated code differs only in whitespace.
    #[test]
    fn formatting_keeps_the_generated_code() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures");
        let squash = |s: String| s.split_whitespace().collect::<String>();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "effect") {
                let src = std::fs::read_to_string(&path).unwrap();
                let a = compile(&src, &Options::default());
                let b = compile(&format(&src).unwrap(), &Options::default());
                assert_eq!(squash(a.code), squash(b.code), "{}", path.display());
                assert_eq!(
                    a.diagnostics.len(),
                    b.diagnostics.len(),
                    "{}",
                    path.display()
                );
            }
        }
    }
}
