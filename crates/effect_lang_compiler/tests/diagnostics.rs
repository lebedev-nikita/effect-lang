//! Constructs the compiler rejects, with the code and the source text the error points at.

use effect_lang_compiler::diagnostics::{MISPLACED, REMOVED, RESERVED, SCHEMA, UNUSED};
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

fn valid(src: &str) {
    let out = compile(src, &Options::default());
    assert!(out.diagnostics.is_empty(), "{src}\n{:#?}", out.diagnostics);
}

// spec: typescript, services
#[test]
fn reserved_names() {
    check("const match = 1", RESERVED, "match");
    check("const each = 1", RESERVED, "each");
    check("import { error } from \"x\"", RESERVED, "error");
    check("const $x = 1", RESERVED, "$x");
    check("fn f(scope: number) { return scope }", RESERVED, "scope");
    check("service S {\n  fn use(): void\n}", RESERVED, "use");
}

// spec: typescript
#[test]
fn reserved_names_suggest_as_only_in_imports() {
    let message = |src: &str| {
        let out = compile(src, &Options::default());
        let d = out.diagnostics.iter().find(|d| d.code == RESERVED);
        d.map(|d| d.message.clone()).unwrap_or_default()
    };
    let rename =
        "'error' is a reserved word; choose another name, or rename it with 'as' when importing";
    let choose = "'error' is a reserved word; choose another name";
    assert_eq!(message("import { error } from \"x\""), rename);
    assert_eq!(message("import { x as error } from \"x\""), rename);
    assert_eq!(message("import error from \"x\""), rename);
    assert_eq!(message("import * as error from \"x\""), rename);
    assert_eq!(message("const error = 1"), choose);
    assert_eq!(message("const { error } = result"), choose);
    assert_eq!(message("const f = (error: Error) => error"), choose);
    assert_eq!(message("const f = error => error"), choose);
    assert_eq!(message("fn f(error: string) { return error }"), choose);
    assert_eq!(message("function error() {}"), choose);
    assert_eq!(
        message("fn f() {\n  try { g()! } catch (error) { return 1 }\n}"),
        choose
    );
}

// spec: typescript, try
#[test]
fn removed_typescript_syntax() {
    check("const a = b == c", REMOVED, "==");
    check("var x = 1", REMOVED, "var");
    check("switch (x) {}", REMOVED, "switch");
    check("class X {}", REMOVED, "class");
    check("if (x) y()", REMOVED, "y");
    check("for (k in o) {}", REMOVED, "in");
    check(
        "fn f() {\n  try { g()! } catch e { return 1 }\n}",
        REMOVED,
        "e {",
    );
    check(
        "error E {}\nfn f() {\n  try { g()! } catch .E(e) { return 1 }\n}",
        REMOVED,
        "(e)",
    );
    check("const f = async () => 1", REMOVED, "async");
}

// spec: try
#[test]
fn catch_without_a_binding() {
    valid("fn f() {\n  return try { g()! } catch { null }\n}");
    valid("error A {}\nfn f() {\n  return try { g()! } catch .A { 1 } catch { 2 }\n}");
    valid("fn f() {\n  try { g()! } catch {}\n}");
    valid("const f = () => {\n  try { return g() } catch { return null }\n}");
    valid("const f = () => {\n  try { g() } catch {} finally { h() }\n}");
    check(
        "error A {}\nfn f() {\n  return try { g()! } catch { 1 } catch .A { 2 }\n}",
        effect_lang_compiler::diagnostics::SYNTAX,
        "catch { 1 }",
    );
    // Used as a value, it needs a value like any other arm.
    check(
        "fn f() {\n  return try { g()! } catch {}\n}",
        MISPLACED,
        "}\n}",
    );
}

// spec: typescript
#[test]
fn type_assertions() {
    check("const a = b as string", REMOVED, "as");
    check("const a = b as unknown as T", REMOVED, "as");
    check("const a = <string>b", REMOVED, "<string>");
    valid("const a = [1, 2] as const");
    valid("const b = { x: 1 } satisfies { x: number }");
    valid("const id = <T>(x: T) => x");
}

// spec: typescript
#[test]
fn type_arguments_and_comparisons() {
    valid("const t = initTRPC.context<{ root: string; directory: string }>().create()");
    valid("const m = new Map<string, { a: string; b: number }>()");
    valid("const u = f<Array<{ a: string; b: number }>>(1)");
    valid("const a = b < c; const d = e > (f)");
    valid("const a = (b < c) === (d > (e))");
}

// spec: loops
#[test]
fn if_and_for_are_statements() {
    check("const a = if (b) { c } else { d }", REMOVED, "if");
    check("const a = for (const x of xs) { x }", REMOVED, "for");
}

// spec: run, await, resources, par
#[test]
fn effects_outside_effectful_code() {
    check("g()!", MISPLACED, "!");
    check("fn f() {\n  const h = () => { g()! }\n}", MISPLACED, "!");
    check("const x = await p", MISPLACED, "await");
    check("fn f() {\n  await g()!\n}", MISPLACED, "g()!");
    check("fn f() {\n  await.signal\n}", MISPLACED, "await.signal");
    check("const f = () => { defer g() }", MISPLACED, "defer");
    check(
        "const f = (xs: number[]) => each (const x of xs) par 2 { x }",
        MISPLACED,
        "par",
    );
}

// spec: variants
#[test]
fn variants() {
    check("fn f(p: P) {\n  return p === .Cash()\n}", MISPLACED, "===");
    check("const c = .Cash", MISPLACED, ".Cash");
    check(
        "const d = (p: P) => match (p) {\n  .Cash() => 1,\n}",
        MISPLACED,
        "()",
    );
}

// spec: typescript, par, match
#[test]
fn unused_values() {
    check("fn f(x: number) {\n  x * 2\n}", UNUSED, "x * 2");
    check("const f = (x: number) => { x }", UNUSED, "x }");
    check(
        "fn f(xs: number[]) {\n  each (const x of xs) { log(x) }\n}",
        UNUSED,
        "each",
    );
    check("fn f() {\n  try { g()! } catch .E { 0 }\n}", UNUSED, "0 }");
    check(
        "fn f(p: P) {\n  match (p) {\n    .A => 1,\n    _ => {},\n  }\n}",
        UNUSED,
        "1,",
    );
}

// spec: values
#[test]
fn blocks_used_as_values() {
    check(
        "fn f(a: boolean) {\n  const x = try { if (a) { 1 } else { 2 } } catch (e) { 3 }\n  return x\n}",
        MISPLACED,
        "if (a)",
    );
    check(
        "fn f(ys: number[]) {\n  const x = scope { for (const y of ys) { log(y) } }\n  return x\n}",
        MISPLACED,
        "for (const y",
    );
    check(
        "fn f() {\n  const x = scope { const y = g()! }\n  return x\n}",
        MISPLACED,
        "const y",
    );
    check(
        "fn f() {\n  const x = try { g()! } catch .E { }\n  return x\n}",
        MISPLACED,
        " }",
    );
    check(
        "fn f(p: P) {\n  return match (p) {\n    .A => { const a = 1 },\n    _ => 2,\n  }\n}",
        MISPLACED,
        "const a",
    );
}

// spec: par, resources, try
#[test]
fn loops() {
    check(
        "fn f(xs: string[]) {\n  for (const x of xs) par { g(x)! }\n}",
        MISPLACED,
        "par",
    );
    check(
        "fn f(xs: string[]) {\n  for (const x of xs) par 2 { break }\n}",
        MISPLACED,
        "break",
    );
    check(
        "fn f(xs: string[]) {\n  return each (const x of xs) par 2 {\n    if (x) { break }\n    x\n  }\n}",
        MISPLACED,
        "break",
    );
    check(
        "fn f(xs: string[]) {\n  return each (const x of xs) par 2 {\n    if (x) { return 1 }\n    x\n  }\n}",
        MISPLACED,
        "return",
    );
    check("fn f() {\n  defer { return }\n}", MISPLACED, "return");
    check(
        "fn f() {\n  try { g()! } finally { h() }\n}",
        MISPLACED,
        "finally",
    );
    check("break", MISPLACED, "break");
}

// spec: data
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

// spec: data
#[test]
fn object_types_in_fields() {
    // Every field type that has no schema is reported; none becomes Schema.Unknown silently.
    let object = |src: &str, at: &str| {
        let out = compile(src, &Options::default());
        let found = out.diagnostics.iter().any(|d| {
            d.code == SCHEMA
                && src[d.start as usize..].starts_with(at)
                && d.message.contains("declare a struct")
        });
        assert!(found, "{src}: {:#?}", out.diagnostics);
    };
    object("struct Holder { pos: { x: number, y: number } }", "{ x");
    object(
        "struct Holder { pos: { x: number; y: number } | null }",
        "{ x",
    );
    object(
        "struct Holder {\n  pos: {\n    x: number\n  }\n  name: string\n}",
        "{\n",
    );
    object("error Failed { at: { line: number } }", "{ line");
    object("enum Shape {\n  Point { at: { x: number } }\n}", "{ x");
    object("struct Holder { all: Array<{ x: number }> }", "{ x");
    // The fields after it are still read, and a declared struct is the way to write the shape.
    let out = compile(
        "struct Holder {\n  pos: { x: number }\n  name: string\n}",
        &Options::default(),
    );
    assert_eq!(out.diagnostics.len(), 1, "{:#?}", out.diagnostics);
    assert!(out.code.contains("name: $Schema.String"), "{}", out.code);
    valid("struct Point { x: number, y: number }\nstruct Holder { pos: Point }");
}

#[test]
fn valid_code_has_no_diagnostics() {
    valid(
        "import { Effect } from \"effect\"\nfn f(xs: number[]) {\n  const ys = each (const x of xs) par 4 { Effect.succeed(x)! }\n  return ys\n}\n",
    );
    valid("const a = b ? c : d; const e = f\n  ? .Cash()\n  : .Card({ last4: \"1234\" });\n");
    valid("if (name) { log(name) }\nwhile (queue.length) { queue.pop() }\n");
    valid("let a = 0\nlet b = 0\na = b = 1\nconst n = a++\n");
    valid(
        "fn f(id: string) {\n  const user = try {\n    if (id === \"root\") { return admin }\n    const found = find(id)!\n    found.active ? found : guest\n  } catch .NotFound {\n    return null\n  }\n  return user\n}\n",
    );
    valid(
        "fn f(ids: string[]) {\n  return each (const id of ids) par 4 {\n    const user = find(id)!\n    if (user.hidden) { continue }\n    user.name\n  }\n}\n",
    );
    valid(
        "const names = (ids: string[]) => each (const id of ids) {\n  if (!id) { continue }\n  if (id === \"stop\") { break }\n  id.toUpperCase()\n}\n",
    );
    valid(
        "fn f(path: string) {\n  return scope {\n    const file = open(path)!\n    each (const line of file.lines) { line.trim() }\n  }\n}\n",
    );
}

// spec: values, match, typescript
#[test]
fn statements_where_values_go() {
    use effect_lang_compiler::diagnostics::SYNTAX;
    check("const y = throw", SYNTAX, "throw");
    check(
        "const f = (s: string) => s.length > 0 ? s : return 0",
        SYNTAX,
        "return",
    );
    check(
        "const f = (s: string) => match (s) {\n  \"a\" => const x = 1,\n  _ => 1,\n}",
        SYNTAX,
        "const",
    );
    check(
        "const f = (xs: number[]) => each (const x of xs) {\n  { value: x }\n}",
        SYNTAX,
        "{ value",
    );
    check("outer: for (const x of xs) { break }", REMOVED, "outer");
    valid("const o = { return: 1, default: 2, throw: 3 }\nconst p = o.return + o.throw");
}

// spec: match, try, par, run
#[test]
fn messages_for_near_misses() {
    use effect_lang_compiler::diagnostics::SYNTAX;
    check(
        "enum P { A, B }\nconst f = (p: P) => p is .A(a)",
        MISPLACED,
        "(a)",
    );
    check(
        "enum P { A { x: number }, B { x: number } }\nconst f = (p: P) => match (p) {\n  .A(a) | .B => 1,\n}",
        SYNTAX,
        "a) |",
    );
    check(
        "fn f() {\n  return try { g()! } catch (e: unknown) { 0 }\n}",
        SYNTAX,
        "unknown",
    );
    check(
        "fn f() {\n  return try { g()! } catch ({ x }) { 0 }\n}",
        SYNTAX,
        "{ x }",
    );
    let out = compile(
        "fn f() {\n  return try { await g() } catch ({ cause }) { 0 }\n}",
        &Options::default(),
    );
    assert_eq!(
        out.diagnostics[0].message,
        "A catch without tags binds a name, as in catch (e); fields are destructured after tags: \
         catch ({ id }: .NotFound), or catch ({ cause }: .UnknownError) for the exception that \
         UnknownError wraps"
    );
    check(
        "fn f(xs: number[], n: number) {\n  for (const x of xs) par n + 1 { g(x)! }\n}",
        SYNTAX,
        "+ 1",
    );
    check(
        "fn f(xs: number[]) {\n  return each (const x of xs) par 2 { return x }\n}",
        MISPLACED,
        "return x",
    );
    check(
        "const f = (m: Map<string, number>) => m.get(\"a\")!",
        MISPLACED,
        "!",
    );
}

// spec: match
#[test]
fn several_patterns_and_jumps_in_arms() {
    valid(
        "enum P { A, B, C }\nconst f = (p: P) => p is .A | .B\nconst g = (p: P) => p is not .A | .B | .C",
    );
    valid(
        "enum P { A { x: number }, B { x: number }, C }\nconst f = (p: P) => match (p) {\n  .A | .B(v) => v.x,\n  .C => 0,\n}",
    );
    valid(
        "error E { x: number }\nerror F { x: number }\nfn f(g: () => Effect.Effect<number, E | F>) {\n  return try { g()! } catch ({ x }: .E | .F) { x }\n}",
    );
    valid(
        "error Missing {}\nfn f(o: Option.Option<number>) {\n  const v = match (o) {\n    .Some({ value }) => value,\n    .None => throw new Missing(),\n  }\n  return v\n}",
    );
    valid(
        "const f = (xs: number[]) => {\n  let n = 0\n  for (const x of xs) {\n    n += match (x) {\n      0 => continue,\n      -1 => break,\n      _ => x,\n    }\n  }\n  return n\n}",
    );
    valid(
        "const f = (s: string) => {\n  match (s) {\n    \"a\" => return,\n    _ => console.log(s),\n  }\n}",
    );
}

// spec: services
#[test]
fn helpers_in_layers() {
    check(
        "service C {\n  fn count(): number\n}\nlayer L: C {\n  fn helper() { return 1 }\n  fn count() { return helper()! }\n}",
        MISPLACED,
        "helper() {",
    );
    valid(
        "service C {\n  fn count(): number\n}\nlayer L: C {\n  const helper = fn () { return 1 }\n  fn count() { return helper()! }\n}",
    );
    // The methods of an imported service are not known here; tsc checks them.
    valid("import { C } from \"./c.effect\"\nlayer L: C {\n  fn anything() { return 1 }\n}");
}

// spec: services
#[test]
fn methods_that_hide_module_names() {
    let service =
        "service F {\n  fn lstat(path: string): number\n  fn size(path: string): number\n}\n";
    // The method calls itself where the import was meant.
    check(
        &format!(
            "import {{ lstat }} from \"node:fs\"\n{service}layer L: F {{\n  fn lstat(path) {{ return try lstat(path).size }}\n  fn size(path) {{ return 1 }}\n}}"
        ),
        MISPLACED,
        "lstat(path) {",
    );
    // Another method, a callback and a template refer to it too, as does a shorthand property.
    check(
        &format!(
            "import {{ lstat }} from \"node:fs\"\n{service}layer L: F {{\n  fn lstat(path) {{ return 1 }}\n  fn size(path) {{ return [path].map((p) => `${{lstat(p)}}`).length }}\n}}"
        ),
        MISPLACED,
        "lstat(path) {",
    );
    check(
        &format!(
            "const lstat = (p: string) => p.length\n{service}layer L: F {{\n  fn lstat(path) {{ return 1 }}\n  fn size(path) {{ return {{ lstat }}.lstat(path)! }}\n}}"
        ),
        MISPLACED,
        "lstat(path) {",
    );
    check(
        &format!(
            "fn lstat(p: string) {{ return p.length }}\n{service}layer L: F {{\n  fn lstat(path) {{ return 1 }}\n  fn size(path) {{ return lstat(path)! }}\n}}"
        ),
        MISPLACED,
        "lstat(path) {",
    );
    // A name the layer body does not mention, or mentions only as a member or a key, is allowed.
    valid(&format!(
        "import {{ lstat }} from \"node:fs\"\n{service}layer L: F {{\n  fn lstat(path) {{ return 1 }}\n  fn size(path) {{ return {{ lstat: 1 }}.lstat + path.length }}\n}}\nexport const both = [lstat, L]"
    ));
}

// spec: services, data
#[test]
fn layers_and_enums() {
    check(
        "service G {\n  fn prefix(): string\n}\nlayer L(prefix: string): G {\n  fn prefix() { return prefix }\n}",
        MISPLACED,
        "prefix() {",
    );
    check(
        "service G {\n  fn n(): number\n}\nlayer L: G {\n  const n = 1\n  fn n() { return n }\n}",
        MISPLACED,
        "n() {",
    );
    check(
        "enum Token { Type { name: string }, Value }",
        RESERVED,
        "Type",
    );
    check(
        "enum C { Red, Green }\nconst f = (c: C) => match (c) {\n  .Red => 1,\n  .Green | .Red => 2,\n}",
        MISPLACED,
        ".Red => 2",
    );
}

// spec: data
#[test]
fn fields() {
    let src = "struct A {\n  x: [string, number]\n  y: Record<string, number>\n  f: (a: number) => string\n  z: string\n}";
    check(src, SCHEMA, "[string");
    check(src, SCHEMA, "Record");
    check(src, SCHEMA, "(a: number)");
    check(
        "struct B {\n  name: string\n  label() { return this.name }\n}",
        effect_lang_compiler::diagnostics::SYNTAX,
        "label()",
    );
    check(
        "struct B {\n  name: string\n  set label(v: string) {}\n}",
        effect_lang_compiler::diagnostics::SYNTAX,
        "set label",
    );
    check(
        "enum V { A { x: number, get y() { return 1 } } }",
        effect_lang_compiler::diagnostics::SYNTAX,
        "get y",
    );
}

// spec: data
#[test]
fn getters() {
    valid(
        "struct B {\n  name: string\n  get label(): string { return this.name }\n}\nerror E {\n  id: string\n  get message() { return this.id }\n}",
    );
    check(
        "struct B {\n  name: string\n  get name() { return 1 }\n}",
        MISPLACED,
        "name() {",
    );
    check(
        "error E {\n  get stack() { return \"\" }\n}",
        RESERVED,
        "stack",
    );
    check(
        "struct B {\n  get y(n: number) { return n }\n}",
        effect_lang_compiler::diagnostics::SYNTAX,
        "n: number",
    );
    check(
        "struct B {\n  get y() { return Effect.succeed(1)! }\n}",
        MISPLACED,
        "!",
    );
}

// spec: fn
#[test]
fn generic_fn_signatures() {
    // The checks of a partial signature stand outside the function, where its type parameters
    // do not exist.
    check(
        "fn first<A>(xs: readonly A[]): A {\n  return xs[0]\n}",
        MISPLACED,
        "<A>",
    );
    valid("fn first<A>(xs: readonly A[]): A throws never uses never {\n  return xs[0]\n}");
}

// spec: fn
#[test]
fn a_statement_that_starts_with_fn_name_is_a_declaration() {
    check(
        "fn main() {\n  return 1\n}().pipe(Effect.runFork)",
        effect_lang_compiler::diagnostics::SYNTAX,
        ").pipe",
    );
    valid("export const program = fn main() {\n  return 1\n}()");
    valid("Effect.runFork(fn main() {\n  return 1\n}())");
}

// spec: fn, resources, match
#[test]
fn newer_valid_forms() {
    valid("fn first<A>(xs: readonly A[]) {\n  return xs[0]\n}");
    valid("const twice = fn <T extends string>(x: T) {\n  return `${x}${x}`\n}");
    valid(
        "fn f(a: Ref.Ref<number>) {\n  const n = Ref.get(a)!\n    release Ref.update(a, (x) => x - 1)!\n  return n\n}",
    );
    valid("enum P { A, B }\ninterface O { p?: P }\nconst f = (o?: O) => o?.p is .A");
}

// spec: typescript
#[test]
fn typescript_forms_that_work() {
    valid("const g = () => {\n  return;\n}");
    valid("const f = (x: number) => { if (x > 1) { return 1 } return 2 }");
    valid("const has = (k: string, o: object) => {\n  return k\n    in o\n}");
    valid(
        "const f = (n: number) => {\n  let s = 0\n  for (let i = 0, j = n; i < j; i++, j--) {\n    s += i\n  }\n  return s\n}",
    );
    valid("fn avg(a: E, b: E) {\n  return a! / b! / 2\n}");
    valid("const only = (k: number) => match (k) {\n  _ => \"x\",\n}");
}

// spec: values
#[test]
fn places_that_cannot_hold_blocks() {
    check(
        "const f = (k: number, t: string = match (k) { 1 => \"a\", _ => \"b\" }) => t",
        MISPLACED,
        "t: string",
    );
    check(
        "fn f(o?: { g(x: number[]): void }, xs: number[]) {\n  o?.g(each (const x of xs) { x })\n}",
        MISPLACED,
        "o?.g",
    );
    check(
        "fn f<T>(xs: T[]): T | undefined {\n  return xs[0]\n}",
        MISPLACED,
        "<T>",
    );
    check(
        "const f = (o: string[] | undefined, k: number) => o?.[match (k) { 0 => 1, _ => 0 }]",
        MISPLACED,
        "match (k)",
    );
    check(
        "const f = (o: { a: string[] } | undefined, k: number) => o?.a[match (k) { _ => 0 }]",
        MISPLACED,
        "match (k)",
    );
    // A block in the object of an optional chain runs every time, so it is allowed.
    valid("const f = (k: number) => match (k) { 0 => undefined, _ => [\"a\"] }?.[0]");
    valid(
        "const f = (k: number) => {\n  let i = 0\n  do {\n    i++\n    if (i === 1) { continue }\n  } while (match (i) { 3 => false, _ => true })\n  return i\n}",
    );
}

// spec: run, resources
#[test]
fn messages_for_newline_mistakes() {
    use effect_lang_compiler::diagnostics::SYNTAX;
    check(
        "enum P { A, B }\nconst f = (c: boolean): P => c ?.A() : .B()",
        SYNTAX,
        "?.A",
    );
    check(
        "fn g() {\n  const x = eff()\n  !\n  return x\n}",
        SYNTAX,
        "!\n",
    );
    check("const h = () => { a: 1 }", REMOVED, "a: 1");
    check(
        "function over(a: string): string\nfunction over(a: any) {\n  return a\n}",
        REMOVED,
        "function over(a: string)",
    );
    check(
        "fn f(xs: number[]) {\n  for (const x of xs) par 2 {\n    try {\n      if (g()! > 0) { break }\n    } catch .Boom {\n      g()!\n    }\n  }\n}",
        MISPLACED,
        "break }",
    );
}

// spec: blocks
#[test]
fn blocks_do_not_assign_outer_variables() {
    let wrap =
        |body: &str| format!("fn f(ids: string[]) {{\n  let n = 0\n  {body}\n  return n\n}}");
    // Each kind of block, with the kind in the message.
    for (body, kind) in [
        ("try { n = g()! } catch .E { 0 }", "this try block"),
        ("try { g()! } catch .E { n = 1 }", "this catch block"),
        ("try { g()! } catch (e) { n += 1 }", "this catch block"),
        ("scope { n++ }", "this scope block"),
        ("defer { n = 1 }", "this defer block"),
        ("const h = g()! release { n = 1 }", "this release block"),
        ("for (const id of ids) par 2 { --n }", "this for … par body"),
        (
            "const xs = each (const id of ids) par 2 { n = 1; id }",
            "this each … par body",
        ),
    ] {
        let src = wrap(body);
        check(&src, MISPLACED, "n");
        let out = compile(&src, &Options::default());
        assert!(
            out.diagnostics[0].message.contains(kind),
            "{src}: {}",
            out.diagnostics[0].message
        );
    }
    // Destructuring assigns each name.
    check(
        &wrap("let m = 0\n  try { [n, m] = g()! } catch .E { 0 }"),
        MISPLACED,
        "m]",
    );
    check(
        &wrap("try { ({ n } = g()!) } catch .E { 0 }"),
        MISPLACED,
        "n }",
    );
    // A name declared in the block, at any depth, or shadowing an outer one can be assigned.
    valid(&wrap(
        "try { let k = 0; if (k === 0) { k = g()! } } catch (e) { let n = 1; n += 1 }",
    ));
    valid(&wrap("try { g()! } catch (n) { n = null }"));
    valid(&wrap(
        "for (const id of ids) par 2 { let n = id; n = id + 1 }",
    ));
    // An inner block that the assigned name is outside of reports it, not the outer one.
    let src = wrap("const v = try { try { n = g()! } catch .E { 0 } } catch .F { 1 }");
    let out = compile(&src, &Options::default());
    assert_eq!(out.diagnostics.len(), 1, "{:#?}", out.diagnostics);
    assert!(out.diagnostics[0].message.contains("this try block"));
    // Properties, elements and functions in a block are not restricted.
    valid(&wrap(
        "const s = { n: 0 }\n  const xs = [0]\n  try { s.n += 1; xs[0] = 1; const f = () => { n = 2 }; f() } catch .E { log() }",
    ));
    // Plain code keeps JavaScript's try.
    valid("function f() {\n  let n = 0\n  try { n = 1 } catch (e) { n = 2 }\n  return n\n}");
    // A sequential `each` and `match` are not blocks.
    valid(&wrap(
        "const xs = each (const id of ids) { n += 1; id }\n  match (n) { 0 => { n = 1 }, _ => {} }",
    ));
}

// spec: resources
#[test]
fn defer_stands_directly_in_a_body() {
    let defer_at = |src: &str| check(src, MISPLACED, "defer");
    defer_at("fn f(xs: string[]) {\n  for (const x of xs) {\n    defer log(x)\n  }\n}");
    defer_at("fn f(ok: boolean) {\n  if (ok) {\n    defer log(1)\n  }\n}");
    defer_at("fn f() {\n  try {\n    defer log(1)\n    g()!\n  } catch .E { 0 }\n}");
    defer_at("fn f() {\n  {\n    defer log(1)\n  }\n}");
    defer_at(
        "service S {\n  fn m()\n}\nlayer L: S {\n  if (true) {\n    defer log(1)\n  }\n  fn m() {}\n}",
    );
    valid(
        "fn f(xs: string[]) {\n  defer log(0)\n  for (const x of xs) {\n    scope {\n      defer log(x)\n    }\n  }\n}",
    );
    valid(
        "service S {\n  fn m()\n}\nlayer L: S {\n  defer log(1)\n  fn m() {\n    defer log(2)\n  }\n}",
    );
}

// spec: typescript
#[test]
fn loose_equality_is_removed_everywhere() {
    let reported = |src: &str| -> Vec<String> {
        let out = compile(src, &Options::default());
        out.diagnostics
            .iter()
            .map(|d| format!("{} {}", &src[d.start as usize..d.end as usize], d.message))
            .collect()
    };
    assert_eq!(
        reported(
            "const a = x == null\nconst b = `${y != undefined}`\nfn f(p: P) {\n  if (p == .Cash()) { return 1 }\n  return `${`${a == b}`}`\n}"
        ),
        vec![
            "== '==' is not part of the language; use '==='",
            "!= '!=' is not part of the language; use '!=='",
            "== '==' is not part of the language; use '==='",
            "== '==' is not part of the language; use '==='",
        ]
    );
    valid("const a = b === c && d !== e\nconst f = `${g === null} ${h !== undefined}`");
}

// spec: typescript
#[test]
fn more_removed_typescript() {
    check("const a = b != c", REMOVED, "!=");
    check("function* g() { yield 1 }", REMOVED, "function*");
    check("namespace N { const x = 1 }", REMOVED, "namespace");
    check("declare const x: number", REMOVED, "declare");
    check("@dec\nfunction f() {}", REMOVED, "@dec");
    check("for (const x of xs) f(x)", REMOVED, "f(x)");
    check("while (x) f()", REMOVED, "f()");
}

// spec: typescript
#[test]
fn newline_rules() {
    use effect_lang_compiler::parser::parse_module;
    let statements = |src: &str| {
        let (module, diags) = parse_module(src);
        assert!(diags.is_empty(), "{src}: {diags:#?}");
        module.stmts.len()
    };
    // A line that starts with `(`, `[`, `++` or `--` starts a statement.
    assert_eq!(statements("const a = b\n[1, 2].forEach(f)"), 2);
    assert_eq!(statements("let a = 1\n++a"), 2);
    assert_eq!(statements("let a = 1\n--a"), 2);
    check("const a = 1\n(b)", UNUSED, "(b)");
    // A line that starts with `?.`, `instanceof` or `else` continues the one before.
    assert_eq!(statements("const a = b\n?.c"), 1);
    assert_eq!(statements("const a = b\ninstanceof C"), 1);
    assert_eq!(statements("if (a) { b() }\nelse { c() }"), 1);
    // `while` on the line after `do { … }`, an object in parentheses after `=>`, and reserved
    // words as property names.
    valid("fn f(x: boolean) {\n  do {\n    g()\n  }\n  while (x)\n}");
    let out = compile("const f = () => ({ a: 1 })", &Options::default());
    assert!(
        out.code.contains("const f = () => ({ a: 1 })"),
        "{}",
        out.code
    );
    valid("const o = { if: 1, for: 2, match: 3 }\nconst p = o.if + o.match");
}

// spec: await
#[test]
fn operands_of_await_and_try() {
    let msg = "fn f() {\n  return await (await g())\n}";
    check(msg, MISPLACED, "await g()");
    check("fn f() {\n  return await try g()\n}", MISPLACED, "try g()");
}

// spec: try
#[test]
fn catch_forms() {
    use effect_lang_compiler::diagnostics::SYNTAX;
    check("fn f() {\n  try { g()! }\n}", SYNTAX, "try");
    check(
        "fn f() {\n  return try { g()! } catch (e) { 0 } catch .E { 1 }\n}",
        SYNTAX,
        "catch (e)",
    );
    check(
        "fn f() {\n  return try { g()! } catch (e: NotFound) { 0 }\n}",
        SYNTAX,
        "NotFound",
    );
}

// spec: loops
#[test]
fn comma_expressions() {
    use effect_lang_compiler::diagnostics::SYNTAX;
    check("const a = (b, c)", SYNTAX, ", c");
    check("f(), g()", SYNTAX, ", g");
    valid("for (let i = 0, j = 2; i < j; i++, j--) {}");
}

// spec: resources, par, services
#[test]
fn misplaced_release_and_return() {
    use effect_lang_compiler::diagnostics::SYNTAX;
    check(
        "fn f() {\n  let h = g()! release close(h)!\n}",
        SYNTAX,
        "release",
    );
    check(
        "fn f() {\n  const h = g()! release { return 1 }\n}",
        MISPLACED,
        "return",
    );
    check(
        "fn f(xs: string[]) {\n  for (const x of xs) par 2 { return x }\n}",
        MISPLACED,
        "return",
    );
    check(
        "service S {\n  fn m()\n}\nlayer L: S {\n  return 1\n  fn m() {}\n}",
        MISPLACED,
        "return",
    );
}

// spec: match, data
#[test]
fn variant_names_and_comparisons() {
    use effect_lang_compiler::diagnostics::SYNTAX;
    check(
        "enum P { Cash }\nconst f = (p: P) => p !== .Cash()",
        MISPLACED,
        "!==",
    );
    check("enum P { card }", SYNTAX, "card");
    check("enum P { Encoded }", RESERVED, "Encoded");
    check("enum P { Type }", RESERVED, "Type");
    check("type A = B\nstruct B { a: A }", SCHEMA, "A = B");
}
