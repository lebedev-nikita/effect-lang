//! Constructs the compiler rejects, with the code and the source text the error points at.

use effect_lang_compiler::diagnostics::{MISPLACED, REMOVED, RESERVED, SCHEMA};
use effect_lang_compiler::{Options, compile};

fn check(src: &str, code: u32, at: &str) {
    let out = compile(src, &Options::default());
    let found = out
        .diagnostics
        .iter()
        .any(|d| d.code == code && src[d.start as usize..].starts_with(at));
    assert!(
        found,
        "expected effect{code} at {at:?} in {src:?}, got {:#?}",
        out.diagnostics
    );
}

#[test]
fn reserved_names() {
    check("const match = 1", RESERVED, "match");
    check("import { error } from \"x\"", RESERVED, "error");
    check("const $x = 1", RESERVED, "$x");
    check("fn f(scope: number) { scope }", RESERVED, "scope");
    check("service S {\n  fn use(): void\n}", RESERVED, "use");
}

#[test]
fn removed_typescript_syntax() {
    check("const a = b === c", REMOVED, "===");
    check("const a = b ? c : d", REMOVED, "?");
    check("var x = 1", REMOVED, "var");
    check("switch (x) {}", REMOVED, "switch");
    check("class X {}", REMOVED, "class");
    check("if (x) y()", REMOVED, "y");
    check("a()\n; b()", REMOVED, ";");
    check("for (k in o) {}", REMOVED, "in");
    check(
        "fn f() {\n  try { g()! } catch (e) { 1 }\n}",
        REMOVED,
        "catch",
    );
    check("const f = async () => 1", REMOVED, "async");
}

#[test]
fn effects_outside_effectful_code() {
    check("g()!", MISPLACED, "!");
    check("fn f() {\n  const h = () => { g()! }\n}", MISPLACED, "!");
    check("const x = await p", MISPLACED, "await");
    check("fn f() {\n  await g()!\n}", MISPLACED, "g()!");
    check("fn f() {\n  await.signal\n}", MISPLACED, "await.signal");
    check("const f = () => { defer g() }", MISPLACED, "defer");
}

#[test]
fn variants() {
    check("fn f(p: P) {\n  p == .Cash()\n}", MISPLACED, "==");
    check("const c = .Cash", MISPLACED, ".Cash");
    check(
        "const d = (p: P) => match (p) {\n  .Cash() => 1,\n}",
        MISPLACED,
        "()",
    );
}

#[test]
fn loops_and_blocks() {
    check(
        "fn f(xs: string[]) {\n  for (const x of xs) par { x }\n}",
        MISPLACED,
        "par",
    );
    check(
        "fn f(xs: string[]) {\n  for (const x of xs) par 2 { break }\n}",
        MISPLACED,
        "break",
    );
    check("fn f() {\n  defer { return }\n}", MISPLACED, "return");
    check(
        "fn f(a: boolean) {\n  const x = if (a) { 1 }\n  x\n}",
        MISPLACED,
        "if",
    );
    check(
        "fn f() {\n  const x = scope { const y = 1 }\n  x\n}",
        MISPLACED,
        "{",
    );
    check(
        "fn f() {\n  try { g()! } finally { h() }\n}",
        MISPLACED,
        "finally",
    );
    check("break", MISPLACED, "break");
}

#[test]
fn schemas() {
    check("struct S { f: () => void }", SCHEMA, "(");
    check("struct S { m: Map<string, number> }", SCHEMA, "Map");
    check("struct S { x: Missing }", SCHEMA, "Missing");
    check(
        "import type { T } from \"t\"\nstruct S { x: T }",
        SCHEMA,
        "T }",
    );
    check("interface I {}\nstruct S { x: I }", SCHEMA, "I }");
}

#[test]
fn valid_code_has_no_diagnostics() {
    let src = "import { Effect } from \"effect\"\nfn f(xs: number[]) {\n  const ys = for (const x of xs) par 4 { Effect.succeed(x)! }\n  ys\n}\n";
    let out = compile(src, &Options::default());
    assert!(out.diagnostics.is_empty(), "{:#?}", out.diagnostics);
}
