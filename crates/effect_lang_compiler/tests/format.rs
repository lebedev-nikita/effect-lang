//! The formatter keeps the meaning of the code: the syntax tree after formatting is the one before
//! it, up to whitespace, quotes, semicolons and trailing commas. Formatting twice changes nothing,
//! and every comment survives.

mod common;

use std::path::Path;

use effect_lang_compiler::format::{FormatOptions, TrailingComma, format};
use effect_lang_compiler::parser::parse_module;
use effect_lang_compiler::scanner::{TokenKind, template_parts, tokenize, tokenize_with_comments};
use effect_lang_compiler::{Options, compile};

/// The token texts of `src[start..end]`, without separators, with strings compared by value and
/// a single arrow parameter compared without its parentheses. The text of a template literal is
/// compared as written, and the code inside its `${…}` as tokens.
fn tokens(src: &str, start: usize, end: usize) -> String {
    // A span that is only an operator, such as `/`, can read as the start of a regex alone.
    let Ok(toks) = tokenize(src, start, end) else {
        return src[start..end].trim().to_string();
    };
    let texts: Vec<String> = toks
        .iter()
        .filter(|t| t.kind != TokenKind::Eof)
        .map(|t| {
            let text = &src[t.start as usize..t.end as usize];
            if t.kind == TokenKind::String {
                let inner = &text[1..text.len() - 1];
                format!("<{}>", inner.replace("\\'", "'").replace("\\\"", "\""))
            } else if t.kind == TokenKind::Template {
                let (start, end) = (t.start as usize, t.end as usize);
                let mut out = String::new();
                let mut from = start;
                for (dollar, a, b) in template_parts(src, start, end).unwrap() {
                    out.push_str(&src[from..dollar + 2]);
                    out.push_str(&tokens(src, a, b));
                    from = b;
                }
                out.push_str(&src[from..end]);
                out
            } else {
                text.to_string()
            }
        })
        .filter(|t| !matches!(t.as_str(), "," | ";" | "(" | ")"))
        .collect();
    let mut out: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < texts.len() {
        let ident = |s: &str| {
            s.chars()
                .next()
                .is_some_and(|c| c.is_alphabetic() || c == '_' || c == '$')
        };
        if texts[i] == "("
            && i + 3 < texts.len()
            && ident(&texts[i + 1])
            && texts[i + 2] == ")"
            && texts[i + 3] == "=>"
        {
            out.push(&texts[i + 1]);
            i += 3;
            continue;
        }
        // A leading `|` of a union means nothing.
        let leading = matches!(out.last(), None | Some(&("=" | "(" | "<" | ":" | "[")));
        if texts[i] != "|" || !leading {
            out.push(&texts[i]);
        }
        i += 1;
    }
    out.join(" ")
}

/// The syntax tree with every span replaced by the tokens it covers. Parentheses are left out:
/// the formatter adds them around a `return` value that breaks, and the tree still shows the
/// grouping.
fn shape(src: &str) -> String {
    let (module, diags) = parse_module(src);
    assert!(
        diags.iter().all(|d| d.code == 1003),
        "parse errors: {diags:?}\n{src}"
    );
    let dbg = strip_parens(format!("{module:?}"));
    let mut out = String::new();
    let mut rest = dbg.as_str();
    const OPEN: &str = "Span { start: ";
    while let Some(i) = rest.find(OPEN) {
        out.push_str(&rest[..i]);
        let after = &rest[i + OPEN.len()..];
        let comma = after.find(',').unwrap();
        let start: usize = after[..comma].parse().unwrap();
        let after = &after[comma + ", end: ".len()..];
        let close = after.find(" }").unwrap();
        let end: usize = after[..close].parse().unwrap();
        out.push('[');
        out.push_str(&tokens(src, start, end));
        out.push(']');
        rest = &after[close + 2..];
    }
    out.push_str(rest);
    out
}

/// Replaces `Expr { kind: Paren(inner), span: … }` with `inner`.
fn strip_parens(mut dbg: String) -> String {
    const OPEN: &str = "Expr { kind: Paren(";
    while let Some(at) = dbg.find(OPEN) {
        let body = at + OPEN.len();
        let mut depth = 1;
        let mut end = body;
        for (i, c) in dbg[body..].char_indices() {
            match c {
                '(' | '{' | '[' => depth += 1,
                ')' | '}' | ']' => {
                    depth -= 1;
                    if depth == 0 {
                        end = body + i;
                        break;
                    }
                }
                _ => {}
            }
        }
        let inner = dbg[body..end].to_string();
        // Skip `, span: Span { start: …, end: … } }` after the closing parenthesis.
        let rest = &dbg[end + 1..];
        let close = rest.find(" } }").unwrap() + 4;
        dbg = format!("{}{}{}", &dbg[..at], inner, &rest[close..]);
    }
    dbg
}

fn comments(src: &str) -> Vec<String> {
    let (_, comments) = tokenize_with_comments(src).unwrap();
    comments
        .iter()
        .flat_map(|&(s, e)| {
            src[s as usize..e as usize]
                .lines()
                .map(|l| l.trim().to_string())
                .collect::<Vec<_>>()
        })
        .collect()
}

fn check(name: &str, src: &str, options: &FormatOptions) -> String {
    let out = format(src, options).unwrap_or_else(|d| panic!("{name}: {d:?}"));
    let (a, b) = (shape(src), shape(&out));
    if a != b {
        let i = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
        let from = i.saturating_sub(300);
        panic!(
            "{name}: the syntax tree changed\n--- before\n{}\n--- after\n{}\n--- formatted\n{out}",
            &a[from..(i + 200).min(a.len())],
            &b[from..(i + 200).min(b.len())]
        );
    }
    let again = format(&out, options).unwrap();
    assert_eq!(out, again, "{name}: formatting is not idempotent");
    assert_eq!(
        comments(src),
        comments(&out),
        "{name}: comments changed\n{out}"
    );
    let before = compile(src, &Options::default()).diagnostics.len();
    let after = compile(&out, &Options::default()).diagnostics.len();
    assert_eq!(before, after, "{name}: diagnostics changed\n{out}");
    out
}

fn sources() -> Vec<(String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut out = Vec::new();
    for dir in [
        "tests/fixtures",
        "tests/type-errors",
        "examples/library/src",
    ] {
        let mut entries: Vec<_> = std::fs::read_dir(root.join(dir))
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "effect"))
            .collect();
        entries.sort();
        for p in entries {
            out.push((
                p.display().to_string(),
                std::fs::read_to_string(&p).unwrap(),
            ));
        }
    }
    // The examples of the documentation.
    out.extend(common::all_examples());
    out.push(("stress".into(), STRESS.to_string()));
    out.push(("edge cases".into(), EDGE.to_string()));
    out
}

fn variants() -> Vec<FormatOptions> {
    vec![
        FormatOptions::default(),
        FormatOptions {
            print_width: 40,
            semi: true,
            single_quote: true,
            trailing_comma: TrailingComma::None,
            ..FormatOptions::default()
        },
        FormatOptions {
            print_width: 20,
            use_tabs: true,
            tab_width: 4,
            trailing_comma: TrailingComma::Es5,
            ..FormatOptions::default()
        },
        FormatOptions {
            print_width: 80,
            ..FormatOptions::default()
        },
    ]
}

#[test]
fn formatting_keeps_the_code() {
    for (name, src) in sources() {
        for options in variants() {
            check(&name, &src, &options);
        }
    }
}

fn fmt_with(src: &str, options: FormatOptions) -> String {
    format(src, &options).unwrap()
}

fn fmt(src: &str) -> String {
    fmt_with(src, FormatOptions::default())
}

#[test]
fn layout_follows_prettier() {
    assert_eq!(
        fmt("fn f(a: number) { if (a) { return a } else { return 0 } }"),
        "fn f(a: number) {\n  if (a) {\n    return a\n  } else {\n    return 0\n  }\n}\n"
    );
    assert_eq!(
        fmt("const a = f(1,2,)\nconst b = { x: 1, y: [1, 2,], }\n"),
        "const a = f(1, 2)\nconst b = { x: 1, y: [1, 2] }\n"
    );
    let options = FormatOptions {
        print_width: 40,
        ..FormatOptions::default()
    };
    assert_eq!(
        fmt_with("const total = first(argument) + second(argument)", options),
        "const total =\n  first(argument) + second(argument)\n"
    );
}

#[test]
fn variants_and_newline_rules() {
    // A variant after `?` keeps its space: `?.Cash()` would be optional chaining.
    assert_eq!(
        fmt("const p = paid ? .Card(c) : .Cash()"),
        "const p = paid ? .Card(c) : .Cash()\n"
    );
    // A member that starts with an uppercase letter never starts a line, where it would be a
    // variant.
    let narrow = FormatOptions {
        print_width: 30,
        ..FormatOptions::default()
    };
    let out = fmt_with("x.aaaa(1).Bbbb.cccc(2).dddd(3).eeee(4)", narrow);
    assert!(
        !out.lines().any(|l| l.trim_start().starts_with(".B")),
        "{out}"
    );
    // A statement that would continue the previous line keeps a leading semicolon.
    assert_eq!(fmt("a(); -b()"), "a()\n;-b()\n");
}

#[test]
fn fields_follow_the_object_rule() {
    // Fields written on the line of `{` stay there while they fit, as an object does in Prettier.
    assert_eq!(
        fmt("error NotFound { id: string }\nstruct P {x: number,y: number}"),
        "error NotFound { id: string }\nstruct P { x: number, y: number }\n"
    );
    assert_eq!(
        fmt("struct P {\n  x: number, y: number }"),
        "struct P {\n  x: number\n  y: number\n}\n"
    );
    assert_eq!(
        fmt("enum S {\n  A { x: number }\n  B {\n    y: number\n  }\n}"),
        "enum S {\n  A { x: number }\n  B {\n    y: number\n  }\n}\n"
    );
    let narrow = FormatOptions {
        print_width: 30,
        ..FormatOptions::default()
    };
    assert_eq!(
        fmt_with("struct Person { first: string, last: string }", narrow),
        "struct Person {\n  first: string\n  last: string\n}\n"
    );
    // A `where` list on one line would run into the next field.
    assert_eq!(
        fmt("struct U { name: string where Schema.isMinLength(1), age: number }"),
        "struct U {\n  name: string where Schema.isMinLength(1)\n  age: number\n}\n"
    );
}

#[test]
fn hugged_argument_whose_body_breaks() {
    // An arrow whose object body has to break is not hugged with its parameters broken; the
    // arguments break out instead, the first time and every time after, as in Prettier.
    let narrow = FormatOptions {
        print_width: 15,
        ..FormatOptions::default()
    };
    let once = fmt_with("g(f((abcd) => ({ abcd })))", narrow.clone());
    assert_eq!(
        once,
        "g(\n  f(\n    (\n      abcd,\n    ) => ({\n      abcd,\n    }),\n  ),\n)\n"
    );
    assert_eq!(fmt_with(&once, narrow), once);
}

#[test]
fn hugged_functions_keep_their_code() {
    // A function argument on the line of its call is printed by the code that prints every
    // function: with its `.pipe(…)` and its type parameters.
    let piped = "it.effect(\"x\", fn () {\n  Effect.void!\n}.pipe(Effect.provide(live)))\n";
    assert_eq!(fmt(piped), piped);
    assert_eq!(
        fmt("run(fn (a: number) { return a }.pipe(Effect.retry({ times: 2 })), 1)"),
        "run(fn (a: number) {\n  return a\n}.pipe(Effect.retry({ times: 2 })), 1)\n"
    );
    assert_eq!(
        fmt("run(fn <A>(a: A): A { return a })"),
        "run(fn <A>(a: A): A {\n  return a\n})\n"
    );
}

#[test]
fn invoked_fn_hugs_like_a_function() {
    // `fn () { … }()` gets an effect from a block. As the only or the last argument it stays on
    // the line of the call as an `fn` does, also with a `.pipe(…)` or `!` after it, although
    // Prettier does not hug a call.
    assert_eq!(
        fmt("const layer = Layer.unwrap(fn () { return makeLayer(Config.load()!) }())"),
        "const layer = Layer.unwrap(fn () {\n  return makeLayer(Config.load()!)\n}())\n"
    );
    assert_eq!(
        fmt("store.write(path, fn () { return render(path)! }().pipe(Effect.orDie))!"),
        "store.write(path, fn () {\n  return render(path)!\n}().pipe(Effect.orDie))!\n"
    );
    assert_eq!(
        fmt("console.log(fn () { return 1 }.pipe(Effect.orDie)()!)"),
        "console.log(fn () {\n  return 1\n}.pipe(Effect.orDie)()!)\n"
    );
    // Two of them in a row break the call, as two functions do.
    assert_eq!(
        fmt("f(fn () { return 1 }(), fn () { return 2 }())"),
        "f(\n  fn () {\n    return 1\n  }(),\n  fn () {\n    return 2\n  }(),\n)\n"
    );
}

#[test]
fn getters_and_catch() {
    assert_eq!(
        fmt("error E { id: string, get message() { return this.id } }"),
        "error E {\n  id: string\n  get message() {\n    return this.id\n  }\n}\n"
    );
    assert_eq!(
        fmt(
            "fn f() {\n  return try {\n g()! } catch (e:.A|.B) { e._tag } catch .C { 0 } catch (e) { 1 }\n}"
        ),
        "fn f() {\n  return try {\n    g()!\n  } catch (e: .A | .B) {\n    e._tag\n  } catch .C {\n    0\n  } catch (e) {\n    1\n  }\n}\n"
    );
}

#[test]
fn each_header_breaks_as_oxfmt_breaks_for() {
    // The header of `each` breaks as Oxfmt breaks `for (const row of f(…)!) {`, the same
    // TypeScript with a non-null assertion: inside the iterable, which hugs its last argument or
    // breaks its arguments or its member chain, and never before `of` or `)`.
    let width80 = || FormatOptions {
        print_width: 80,
        ..FormatOptions::default()
    };
    let src = "fn list(ids: string[]) {\n  const rows = each (const row of Rows.findManyByIdentifiers(ids, { includeArchived: true })!) {\n    row.name\n  }\n  for (const row of Rows.findManyByIdentifiersWithAVeryLongName(identifiers, options)!) {\n    row.name\n  }\n  each (const row of someService.rows.findManyByIdentifiers(ids)!.filter((r) => r.ok)) {\n    row.name\n  }\n}\n";
    let oxfmt = "fn list(ids: string[]) {\n  const rows = each (const row of Rows.findManyByIdentifiers(ids, {\n    includeArchived: true,\n  })!) {\n    row.name\n  }\n  for (const row of Rows.findManyByIdentifiersWithAVeryLongName(\n    identifiers,\n    options,\n  )!) {\n    row.name\n  }\n  each (const row of someService.rows\n    .findManyByIdentifiers(ids)!\n    .filter((r) => r.ok)) {\n    row.name\n  }\n}\n";
    assert_eq!(fmt_with(src, width80()), oxfmt);
}

#[test]
fn parentheses_hug_a_literal() {
    // `({ … } satisfies Row)`, the value of an `each` body, keeps `({` and `} satisfies Row)` on
    // the lines of the object, as Oxfmt hugs `({`; it needs its parentheses at the start of a
    // statement, and the printer keeps them where they are written.
    let width80 = || FormatOptions {
        print_width: 80,
        ..FormatOptions::default()
    };
    assert_eq!(
        fmt_with(
            "const objs = each (const id of ids) {\n  ({ id, name: `row ${id}`, createdAt: new Date(), archived: false } satisfies Row)\n}",
            width80()
        ),
        "const objs = each (const id of ids) {\n  ({\n    id,\n    name: `row ${id}`,\n    createdAt: new Date(),\n    archived: false,\n  } satisfies Row)\n}\n"
    );
    assert_eq!(
        fmt_with(
            "const f = () => ([first, second, third, fourth, fifth, sixth, seventh, eighth, ninth] as const)",
            width80()
        ),
        "const f = () =>\n  ([\n    first,\n    second,\n    third,\n    fourth,\n    fifth,\n    sixth,\n    seventh,\n    eighth,\n    ninth,\n  ] as const)\n"
    );
}

#[test]
fn template_expressions_follow_oxfmt() {
    let width80 = || FormatOptions {
        print_width: 80,
        ..FormatOptions::default()
    };
    // The code inside `${…}` is printed and indented as any other code; the text of the
    // template stays as written.
    assert_eq!(
        fmt_with(
            "fn insert(row: Row) {\n  if (row.ok) {\n    sql`INSERT INTO rows ${sql.insert({\n  id: row.id,\n})} AND ${  a.b  } ${f(  x,y )}`!\n  }\n}\n",
            width80()
        ),
        "fn insert(row: Row) {\n  if (row.ok) {\n    sql`INSERT INTO rows ${sql.insert({\n      id: row.id,\n    })} AND ${a.b} ${f(x, y)}`!\n  }\n}\n"
    );
    // Written on one line, it stays there however long; written over several lines, it breaks
    // as any other code, after `${` for a conditional or an operator.
    let long = "const h = `H ${someCall(argumentNumberOne, argumentNumberTwo, argumentNumberThree, four)} end`\n";
    assert_eq!(fmt_with(long, width80()), long);
    assert_eq!(
        fmt_with(
            "const b = `B ${\n  cond ? someLongFunctionName(argumentNumberOne) : otherFunctionName(argumentNumberTwo, three)\n} end`\nconst l = `L ${\n  x\n} end`",
            width80()
        ),
        "const b = `B ${\n  cond\n    ? someLongFunctionName(argumentNumberOne)\n    : otherFunctionName(argumentNumberTwo, three)\n} end`\nconst l = `L ${x} end`\n"
    );
    // When `${` is on a line of the template's own, the code is indented from the start of
    // that line, also inside a group that fits up to the template's first line break.
    assert_eq!(
        fmt_with(
            "fn f() {\n  return `## Materials\n${Object.entries(MATERIAL_FILES[set])\n  .map(([name, title]) => `- ${name}: ${title}`)\n  .join(\";\\n\")}.\n`\n}\nconst q = sql`\n    WHERE ${where({\n  id: row.id,\n})} AND x`",
            width80()
        ),
        "fn f() {\n  return `## Materials\n${Object.entries(MATERIAL_FILES[set])\n  .map(([name, title]) => `- ${name}: ${title}`)\n  .join(\";\\n\")}.\n`\n}\nconst q = sql`\n    WHERE ${where({\n      id: row.id,\n    })} AND x`\n"
    );
    // An expression with a comment stays as written.
    let comment = "const c = `a ${ /* note */ x } b ${\n  y\n} c`\n";
    assert_eq!(fmt(comment), "const c = `a ${ /* note */ x } b ${y} c`\n");
}

#[test]
fn one_line_try() {
    // A `try` used as a value stays on one line when each block holds one expression, it fits,
    // and, as with an object in Prettier, the author wrote it so: no line break after `try {`.
    let one = "const a = try { load(s)! } catch .A { 0 } catch (e) { panic(e) }\n";
    assert_eq!(fmt(one), one);
    assert_eq!(
        fmt("return try { load(s)! }\ncatch (e) {\n  0\n}"),
        "return try { load(s)! } catch (e) { 0 }\n"
    );
    let broken = "const a = try {\n  load(s)!\n} catch (e) {\n  0\n}\n";
    assert_eq!(fmt(broken), broken);
    // Otherwise every block breaks: when it does not fit, for a statement, for a `throw`, and
    // for a comment.
    let narrow = FormatOptions {
        print_width: 30,
        ..FormatOptions::default()
    };
    assert_eq!(
        fmt_with("const a = try { load(s)! } catch (e) { 0 }", narrow),
        broken
    );
    assert_eq!(
        fmt("try { log(s)! } catch (e) { 0 }"),
        "try {\n  log(s)!\n} catch (e) {\n  0\n}\n"
    );
    assert_eq!(
        fmt("const a = try { load(s)! } catch (e) { throw e }"),
        "const a = try {\n  load(s)!\n} catch (e) {\n  throw e\n}\n"
    );
    assert_eq!(
        fmt("const a = try { load(s)! /* c */ } catch (e) { 0 }"),
        "const a = try {\n  load(s)! /* c */\n} catch (e) {\n  0\n}\n"
    );
    // With semicolons, each statement keeps its own.
    let semi = FormatOptions {
        semi: true,
        ..FormatOptions::default()
    };
    assert_eq!(
        fmt_with("const a = try { load(s)! } catch (e) { 0 }", semi),
        "const a = try { load(s)!; } catch (e) { 0; };\n"
    );
}

#[test]
fn comments_before_catch_move_into_its_block() {
    assert_eq!(
        fmt(
            "fn f() {\n  const a = try { g()! } // first\n  catch .A { 1 }\n  // second\n  catch (e) { 2 }\n  return a\n}"
        ),
        "fn f() {\n  const a = try {\n    g()!\n  } catch .A {\n    // first\n    1\n  } catch (e) {\n    // second\n    2\n  }\n  return a\n}\n"
    );
}

#[test]
fn catch_without_a_binding() {
    assert_eq!(
        fmt("fn f() {\n  return try { g()! } catch .C { 0 } catch    { 1 }\n}"),
        "fn f() {\n  return try { g()! } catch .C { 0 } catch { 1 }\n}\n"
    );
    assert_eq!(
        fmt("fn f() {\n  return try {\n g()! } catch .C { 0 } catch    { 1 }\n}"),
        "fn f() {\n  return try {\n    g()!\n  } catch .C {\n    0\n  } catch {\n    1\n  }\n}\n"
    );
    assert_eq!(
        fmt("const h = () => {\n  try { return 1 } catch { return 2 }\n}"),
        "const h = () => {\n  try {\n    return 1\n  } catch {\n    return 2\n  }\n}\n"
    );
}

#[test]
fn arms_and_alternatives() {
    assert_eq!(
        fmt("const f = (o: O) => match (o) { .Some(s) => s.value, .None => throw new Missing() }"),
        "const f = (o: O) => match (o) {\n  .Some(s) => s.value,\n  .None => throw new Missing(),\n}\n"
    );
    assert_eq!(
        fmt("const f = (p: P) => p is not .A|.B"),
        "const f = (p: P) => p is not .A | .B\n"
    );
    assert_eq!(
        fmt("const f = (x: number) => { match (x) { 0 => return, _ => g(x) } }"),
        "const f = (x: number) => {\n  match (x) {\n    0 => return,\n    _ => g(x),\n  }\n}\n"
    );
}

#[test]
fn options() {
    let src = "import {a} from 'x'\nconst s = \"it's\"\nf(aaaaaaaaaa, bbbbbbbbbb)\n";
    let out = fmt_with(
        src,
        FormatOptions {
            semi: true,
            single_quote: true,
            print_width: 20,
            trailing_comma: TrailingComma::None,
            use_tabs: true,
            ..FormatOptions::default()
        },
    );
    assert_eq!(
        out,
        "import { a } from 'x';\nconst s = \"it's\";\nf(\n\taaaaaaaaaa,\n\tbbbbbbbbbb\n);\n"
    );
}

#[test]
fn comments_stay_with_their_items() {
    let src = "const o = {\n  a: 1, // one\n  // before b\n  b: 2,\n}\n\n\n// end\n";
    assert_eq!(
        fmt(src),
        "const o = {\n  a: 1, // one\n  // before b\n  b: 2,\n}\n\n// end\n"
    );
    // A comment the printer cannot place keeps the statement as written.
    assert_eq!(
        fmt("const x = a +  /* c */ b"),
        "const x = a +  /* c */ b\n"
    );
}

#[test]
fn syntax_errors_are_returned() {
    assert!(format("const = 1", &FormatOptions::default()).is_err());
}

const STRESS: &str = r#"// A file header.

import { Effect, Schema } from "effect" // trailing
import type { A, B } from './types'

/** Docs for the type. */
type Long = "aaaaaaaaaaaa" | "bbbbbbbbbbbbbbb" | "cccccccccccccccc" | "dddddddddddddddd" | "eeeeeeee"

interface Handle {
  // the path
  readonly path: string
  readonly log: string[]; readonly run?: (a: number, b?: string) => Promise<void>
}

export fn long(first: string, second: number, third: { a: string, b: number }): string throws E uses R {
  const value = someFunction(first, second, third.a, third.b, "a fairly long string argument")
  const chained = Users.find(first).pipe(Effect.retry({ times: 3 }), Effect.timeout("5 seconds"))!
  const obj = { a: 1, b: "two", // two
    c: [1, 2, 3] }
  const cond = first.length > 10 && second > 100 || third.a === "something long enough to wrap"
  const t = first ? .Cash() : second > 1 ? .Card({ last4: "4242" }) : .Transfer({ iban: first })
  /* before */ const x = 1 /* after */
  setTimeout(() => {
    run(x)
  }, 500)
  each (const item of [1, 2]) { item } // not used
  return value
}

const handler = (event: string, options?: { verbose: boolean }) => console.log(event, options?.verbose ?? false)

fn matched(p: Payment) {
  return match (p) {
    .Card({ last4 }) => `card ${last4}`, // destructure
    .Transfer(t) => {
      const bank = Banks.byIban(t.iban)
      `transfer to ${bank.name}`
    },

    .Cash => "cash"
  }
}
"#;

const EDGE: &str = r#"export * from "./a"
export { a as b, c } from './c'
export type Pick2<T, K extends keyof T> = { [P in K]: T[P] }
export type IsString<T> = T extends string ? "yes" : T extends number ? "number" : "no"
const id = <T,>(x: T): T => x
const box = { get value() { return 1 }, set value(v: number) { console.log(v) }, method() { return 2 } }
fn firstOf<A>(xs: readonly A[]) { return xs[0] }
const pair = fn <A, B>(a: A, b: B) { return [a, b] as const }
export const sum = (n: number) => { let s = 0; for (let i = 0, j = n; i < j; i++, j--) { s += i } return s }
const g = () => { return; }

fn chains(service: Service) {
  const s = service.method(argument).Inner.call(another).more(thirdArgument).final(fourthArgument, fifth)
  const o = maybe?.(1)?.[0]?.value
  const n = new Foo
  const k = - -x + typeof y + (!(z))
  const e = a ** b in c
  const arr = [a, , b]
  const holes = [a,,]
  let one = 1, two = 2
  const { first = 1, second: { third }, ...rest } = source
  const [head, , ...tail] = list
  const tagged = sql`select ${one} from t`
  const lines = format(`
first line
  second line
`)
  const x = a + /* inside */ b
  a()
  ;-b()
  const signal = await fetch(url, { signal: await.signal })
  if (first.length > 10 && second.length > 20 && third.length > 30 && fourth.length > 40) {
    run()
  }
  if (x) {
    // nothing yet
  } else {
  }
  for (;;) { break }
  for (let i = 0, j = 10; i < j; i++) { log(i, j) }
  const fnObj = { [key]: 1, "quoted-key": 2, 'single': 3, method<T>(x: T): T { return x }, get: () => ({ a: 1 }) }
  return a && b && cccccccccccccccccccccccccccccccc && dddddddddddddddddddddddddddddddddd && eeeeeeeeeeeeeeeeeeee
}

/**
 * A documented function.
 * @param x the value
 */
fn documented(x: number) {
  return x
}

struct Checked {
  name: string where Schema.isMinLength(1), Schema.isMaxLength(20)
  // a comment between fields
  age?: number
}

enum Shape {
  Circle { radius: number }
  Rect { width: number, height: number, label: string, description: string, tags: string[] }
  Empty
}

service Store {
  /** Finds a value. */
  fn get(key: string): string throws Missing
  fn set(key: string, value: string) // sets
}

layer StoreMemory: Store {
  const map = new Map<string, string>()
  fn get(key) { return map.get(key) ?? panic("missing") }
  fn set(key, value) { map.set(key, value) }
}

error Gone { id: string
  get message() { return `gone: ${this.id}` } }
struct Pair { left: number, right: number,

  get sum(): number { return this.left + this.right } }
enum Shape { Dot, Line { length: number }, Box {
  w: number
  h: number
} }
const area = (s: Shape) => match (s) {
  .Dot => 0,
  .Line | .Box(b) => b._tag.length, // several patterns, one binding
}
const flat = (s: Shape) => s is .Dot | .Line && s is not .Box
fn sizes(xs: Shape[]) {
  for (const s of xs) {
    const n = match (s) { .Dot => continue, .Line(l) => l.length, .Box => break }
    if (n === 0) { return }
  }
  return try { find()! } catch ({ id }: .Gone | .Missing) { id } catch .Other | .Late { 0 } catch (e) { 1 }
}

it.effect("pipe", fn () {
  Effect.void!
}.pipe(Effect.provide(live)))
run(fn <A>(a: A): A { return a }.pipe(Effect.retry({ times: 2 })), 1)
const hugged = list.map(function <T>(x: T): T { return x })
const unwrapped = Layer.unwrap(fn () { return makeLayer(Config.load()!) }().pipe(Effect.orDie))
store.write(path, fn () { const text = render(path)!
  return text }())!
const recovered = try { load(s)! } catch .NotFound { 0 } catch (e) { panic(e) }
const rows = each (const id of ids) { ({ id, name: `row ${id}`, createdAt: new Date(), archived: false } satisfies Row) }
fn insert(row: Row) {
  if (row.ok) {
    sql`INSERT INTO rows ${sql.insert({
  id: row.id,
  name: row.name,
})} WHERE ${ cond
  ? a : b } AND ${ /* kept */ c }`!
    const prompt = `## Materials
${Object.entries(files).map(([name, title]) => `- ${name}: ${title}`).join(";\n")}.
    ${items.map((item) => {
  return item.name
}).join(", ")}
`
  }
}

export default chains
// The end.
"#;
