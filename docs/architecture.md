# Architecture

This document is for people who change the Effect Lang compiler or its tools. The language itself is described in the
[language reference](language.md).

TypeScript integration targets TypeScript 7.1 content mappers only. Earlier TypeScript versions are out of scope.

## Components

```
crates/
  effect_lang_compiler/    the language: scanner, parser, lowering to TypeScript, span map, formatter, and the
                           rules every host shares: service keys, the text of a diagnostic
  effect_lang_mapper/      the content mapper protocol, and the formatting language server: one JSON-RPC message in,
                           at most one response out
  effect_lang_wasm/        the WebAssembly exports that make `@effect-lang/core`: `compile`, `format`, `handle` for
                           the mapper, `handleFormat` for editors; typed results, and files read through Node's `fs`
packages/
  core/            `@effect-lang/core`: the compiler in `wasm/`, built by `just wasm` (generated, not committed);
                   in `bin/`, the `effect-lang` command, the content mapper process TypeScript starts and the
                   formatting server editors start; in `src/`, the command and the loader for runtimes; the agent
                   skill in `skills/`
  vite-plugin/     compiles `.effect` modules for Vite, `vp pack` and Vitest
editors/
  vscode/          language id, TextMate grammar, content mapper registration
  zed/             language definition and the TypeScript 7 language server
  tree-sitter-effect/ the grammar for Zed, extending tree-sitter-typescript
examples/
  shop/            a program with services, layers and typed errors, and a test that replaces the layers
  library/         a library built from `.effect` files
tests/             fixtures type-checked by `tsc` and run by Vitest
```

All language logic is in `effect_lang_compiler`, which has no dependencies. Everything else is an adapter. The compiler runs as
WebAssembly in both JavaScript hosts, so one artifact serves every platform.

## Packages and releases

- **Two packages.** `@effect-lang/core` is the toolchain: the compiler, the command, the content mapper and the skill,
  so that a project installs one package to type-check and run `.effect` files. The Vite plugin is separate, as Vite
  plugins are, with Vite as a peer dependency.
- **The packages run from `dist/`.** Their own code is written in TypeScript, and Node does not strip types from files
  under `node_modules`, so `just packages` compiles it with `tsc` into `dist/`, keeping the layout of `bin/` and `src/`
  and rewriting `./x.ts` imports to `./x.js`. The manifests point at `dist/`, inside the repository too, and every
  recipe that runs them builds them first. In `@effect-lang/core`, the compiler that `wasm-bindgen` generates is
  CommonJS and lives in `wasm/`, with a `package.json` that says so; the rest of the package is ES modules, and
  reaches the compiler by the package's own name.
- **The packages and the crates share a version**, since they share the compiler; `just publish` refuses to release
  when they differ. `bun publish` replaces `workspace:*` with it. The editor extensions have versions of their own:
  they are released separately, and run the `@effect-lang/core` of the project they open.
- **`just pack-test`** packs the packages, installs the tarballs into a copy of `tests/consumer`, and checks each one
  there as a user would meet it: type checking, the Vite plugin, `effect-lang` under Node and Bun, the formatting
  server, and the skill.
- **`just publish`** runs every check and `just pack-test`, then publishes from a clean `main` that is pushed, refuses a
  version that is already on npm, publishes `@effect-lang/core` before the packages that depend on it, and tags the
  commit `v<version>`. The crates are not published: `@effect-lang/core` ships the compiler.

## How TypeScript 7.1 sees `.effect` files

A content mapper is an external process that turns a non-TypeScript file into virtual TypeScript plus a map back to the
original text. TypeScript type-checks the virtual text and reports results at the original positions.

Sources: the [7.1 beta announcement](https://devblogs.microsoft.com/typescript/announcing-typescript-7-1-beta/), the
[implementing pull request](https://github.com/microsoft/typescript-go/pull/4712), the protocol schema in
`typescript/schemas/contentmapper.schema.json`, and the
[official sample](https://github.com/DanielRosenwasser/content-mapper-sample).

Checked against `typescript@7.1.1-rc`:

- **Configuration** is a top-level `contentMappers` array in `tsconfig.json`. The mapper package declares its command
  under `typescript.contentMapper.exec` in its `package.json`.
- **Transport** is JSON-RPC 2.0 over stdio with `Content-Length` framing. TypeScript sends every request, and sends
  several `transform` requests before earlier ones are answered.
- **`--runExternalCode`** is required for `tsc`. The language server needs `initializationOptions.runExternalCode`.
- **Mappings** may be out of order, but a mapping whose original range overlaps an earlier one is ignored. The compiler
  drops such mappings itself (`dedupe_original` in `code.rs`).
- **No JavaScript is emitted for mapped files.** Declarations are, and `outputExtensions: { ".effect": ".js" }` with
  `rewriteRelativeImportExtensions` names them `greet.d.ts` and rewrites imports to `./greet.js`. The JavaScript comes
  from the bundler plugin; `examples/library` shows the setup.
- **`TS_CONTENT_MAPPER_DEBUG=1`** prints the JSON-RPC traffic.

Taken from the pull request description and not checked: one mapper process serves many projects; a build is up to
date by the mapper's package name and version, so editing the mapper needs a version bump or `--force`; after five
failures TypeScript stops using the mapper; edits such as rename are written back only through verbatim spans.

## Running programs

The `effect-lang` command compiles each `.effect` file when a runtime loads it, or takes the output from a disk cache,
and hands the runtime the generated TypeScript with an inline source map, as if the file were a `.ts` file. Type
checking stays with `tsc`: a content mapper gives `tsc` no JavaScript to emit, and runtimes do not run `tsc`.
`src/register.ts` installs the loader, for `effect-lang` and for `node --import @effect-lang/core/register`.

- **Node 22.18 or later.** A `module.registerHooks` load hook returns the code as `module-typescript`, and Node strips
  its types as it does for a `.ts` file. The hook turns source maps on, so stack traces show `.effect` lines.
- **Deno** runs the same hook but takes only JavaScript from it, so the hook strips the types with
  `module.stripTypeScriptTypes`, which keeps every position. Deno passes an error thrown by a hook on as a
  `TypeError` that has the error's text.
- **Bun** has no `registerHooks`; a runtime plugin returns the code with the `ts` loader.
- **`--check`** runs the project's `tsc --noEmit --runExternalCode` for the nearest `tsconfig.json` before anything
  loads. It runs `tsc` on Node in every runtime, because the content mapper does.
- **`watch`** runs the command in Node's `--watch`, which follows every file the program loads. Bun and Deno do not
  watch files that a plugin or a hook loads, so for them the command restarts the program when a source file of its
  package changes.
- **Service keys** come from `project::key_base` in the compiler, so every host gives a file the same keys: the
  `name` of the nearest `package.json`, then the file's path from it, as in `@acme/users/src/users/Users`.
- **The disk cache** (`src/cache.ts`) keeps the compiler's output in `node_modules/.cache/effect-lang` of the nearest
  directory above the file that has a `node_modules`: a JSON file for each source file, with its key, the code and
  the source map. The key is everything `compile` reads, which is the source, the path, and the path and text of the
  nearest `package.json`, and the compiler: its version and the size, times and inode of its WebAssembly. A build or
  an install changes those, and one `stat` gives them, where reading and hashing the 860 KB file with `node:crypto`
  costs Bun about 3 ms. An entry that does not match the key or cannot be parsed is a miss. A write goes to a
  temporary file that is then renamed, so processes that start together never read half an entry. A file's entry is
  replaced when its key changes, so the directory grows only with the number of files loaded; entries of deleted or
  moved files stay until the directory is removed. Without a `node_modules`, or with one it cannot write, the loader
  compiles every time. `EFFECT_LANG_DISABLE_CACHE=1` turns the cache off.
- **The compiler loads on the first miss.** Instantiating the WebAssembly takes longer than reading every entry, so a
  process whose `.effect` files are all cached, or that loads none, never does it. For the same reason the loader
  takes `node:fs`, `node:path` and `node:url` with `process.getBuiltinModule` when it first needs them: Bun spends
  1.5 ms building them, and a preload in `bunfig.toml` runs in every Bun process of a project.

## Compiler

1. **Scanner** (`scanner.rs`). TypeScript tokens. Every `>` is its own token so that nested type arguments close; the
   parser joins adjacent ones into operators.
2. **Parser** (`parser.rs`). Recursive descent for statements and precedence climbing for expressions. It applies the
   newline rules, which depend on the innermost bracket. Types are not parsed structurally but skipped as a type-shaped
   token run and copied; only field types of data declarations are parsed into `FieldTy`. After a statement that fails
   to parse, it skips to the next line at the same depth and continues.
3. **Lowering** (`lower/`). Produces `Code`: pieces that are copied from the source, synthesized, or synthesized and
   mapped onto a source span. Expressions, identifiers and types are copied so that hover, completion and rename work
   on the original text. Its modules follow the sections of [the specification](spec.md): `statements`, `control`
   (`if`, loops, `each`, `match`), `blocks` (the constructs that become generators of their own), `expressions`,
   `functions`, `data` and `services`; `module` analyzes the whole file first and writes the definitions it starts
   with, and `analysis` answers questions about the syntax tree.
4. **Rendering** (`code.rs`). Turns `Code` into text, the content mapper span map, and a version 3 source map.

### Formatter

`format/` prints a file in the style of Prettier. `print.rs` turns the syntax tree into a document of text, groups and
possible line breaks (`doc.rs`), and the printer fits it into the line width with Prettier's algorithm, including
conditional groups for a callback that stays on the line of its call. Types, interfaces and import lists, which the
parser keeps as source text, are printed from their tokens grouped by brackets (`tokens.rs`).

- **Line breaks follow the newline rules.** The printer breaks only after an operator or an opening bracket, or before
  `?`, `:` or a `.` that is not followed by an uppercase letter. A member such as `.Inner` stays at the end of a line,
  where a line start would make it a variant.
- **Fields follow Prettier's rule for objects.** The fields of a `struct`, `error` or variant written on the line of
  `{` stay on one line while they fit; written with a line break after `{`, they stay one per line. A field with a
  `where` list before another field always breaks the declaration, because the commas would run together.
- **Parentheses are kept as written.** The printer adds them only where Prettier does, around a broken `return` value
  and around a conditional body of an arrow function. Around an object or an array literal, also with `satisfies T`
  or `as T` after it, they hug the literal: `({` … `} satisfies Row)`.
- **The language's own forms get layouts of their own.** `fn () { … }()`, the way to get an effect from a block, stays
  on the line of the call as the only or the last argument, as a function does; Prettier does not hug a call. A `try`
  used as a value, `try { load()! } catch (e) { 0 }`, stays on one line when each block holds one expression, it has
  no `finally` and no comment, it fits, and, as with an object, the author wrote no line break after `try {`;
  otherwise every block breaks.
- **A template literal keeps its text, and the code inside `${…}` follows Oxfmt.** Written on one line, it stays on
  one line however long; written over several lines, it breaks as other code does, and a conditional, an operator, a
  member or `as` also breaks after `${`. Its lines are indented from the enclosing code, or from the start of the
  template's line when `${` starts that line or follows its indentation. An expression with a comment, which the
  scanner's list of comments does not include, is printed as written.
- **Comments are attached to list items:** statements, members, arguments, properties and `match` arms. A statement
  with a comment anywhere else is printed as written, with its lines re-indented.
- **`format()` checks its own result** (`format/verify.rs`) and returns an error instead of text that would change
  the program. The result must parse; its tokens and comments must be those of the source, up to quotes, separators,
  a leading `|` of a union and the parentheses the printer adds; and its syntax tree, without spans and parentheses,
  must be the source's, which catches a line break that the newline rules read differently. The command leaves
  the file as it is and exits with 1, and the editors apply no edit; each shows where the result differs and asks
  for a bug report. On a project of 47 files and 10,000 lines the check adds 13% to formatting natively and 27% to
  `effect-lang fmt --check` in WebAssembly, half of it in writing the two trees with `Debug`.
- **Options come from the project's Prettier or Oxfmt configuration** (`format/config.rs`). `options_for_file` looks
  for the files in `CONFIG_FILES` from the file's directory upwards, through a reader that the CLI and the
  WebAssembly hosts supply. JSON, JSONC and JSON5 files are read in full; JavaScript and
  TypeScript configurations, including the `fmt` block of `vite.config.ts`, only where their values are literals, with
  a warning for each entry of the options that is not, such as `...shared`; YAML and TOML files only at the top
  level, without `overrides`.

### Rules the lowering follows

- **Every check needs a place to report.** The exhaustiveness check of `match` is mapped onto `match`; the argument of
  `await` and the `try` marker onto the keyword; the `satisfies` checks of a partial `fn` signature onto the result
  type and onto `throws` or `uses`. A `fn` that returns a value on some paths and can run off its end gets a final
  `return` mapped onto its closing brace, so that `noImplicitReturns` has nothing to report on the generated function,
  which has no place in the source.
- **`!` checks its operand.** `yield*` accepts any iterable, so `!` on an `Option` or a `Result` would only fail as a
  mismatch of the whole generator, which has no place in the source. `x!` becomes `yield* $run(x)`: `$run` returns
  its argument, and its result type turns anything but an effect into an object that `yield*` rejects at the `!`. A
  `satisfies` check would change how TypeScript infers the operand, so it is not used.
- **Other checks ride on generated code.** A call statement in effectful code becomes `$drop(call) satisfies void`,
  whose type rejects an effect that would never run. A `catch` tag is written as `"Tag" satisfies $Tag<typeof $e>`,
  which rejects a tag the block cannot fail with. A `match` test puts the pattern first, `"Tag" === x._tag`, so that an
  impossible pattern is reported at the pattern. Such checks map onto the source construct, or onto an empty span at
  its start when every token there is already mapped.
- **Code after a syntax error is left out.** The parser skips a statement it cannot read; the lowering drops that
  source, so `tsc` sees no syntax errors of its own besides the compiler's diagnostic.
- **Nothing is mapped twice.** A copy of source text that already has a mapping is either unmapped or mapped onto a
  different span, because TypeScript ignores overlapping originals. The real keyword is emitted unmapped when a check
  uses it as an anchor.
- **Evaluation order is kept.** When an operand needs statements, such as a `match` used as an argument, earlier
  operands move into temporaries first. A right operand of `&&`, `||` or `??` that needs statements runs only when the
  operator would evaluate it.
- **Nested generators report how they ended.** `try`, `catch`, `scope` and blocks with `defer` become nested
  generators. One that code can leave with `return`, `break` or `continue` ends with an object
  `{ $k: "next" | "return" | "break" | "continue" }`, with the value in `$v`, and the enclosing code checks `$k`.
  Every completion has `$k`, because the generators of a `try` and of its `catch` are typed apart and a test for a
  property that only some of them have would not narrow the union. A generator that is the function's result
  (`return try { … }`) or its last statement passes `return` through and needs none of this.
- **A nested generator does not assign outer variables.** TypeScript does not follow an assignment into a closure,
  so after the block it would lose the variable's narrowed type and could not tell whether it was assigned. The
  compiler rejects such an assignment instead (`OuterAssignments` in `lower/blocks.rs`), by lexical scope: a block gives a
  value, and the enclosing code assigns that. A nested block is checked on its own, and a function in a block is
  not followed.
- **A panic stays a defect in plain code.** There `panic` throws an exception marked with
  `Symbol.for("effect-lang/panic")`. The JavaScript handler of `catch (e)` and a `catch` in a plain function rethrow it,
  and `try call()` and `await` turn it back into a defect, so that moving code into a helper function does not let
  `catch (e)` handle a panic.
- **A statement never continues the previous line.** Generated code that starts a statement with `(`, `[`, a template
  or an operator gets a leading `;`, because TypeScript would read it as part of the line before.
- **Data declarations stay where they are.** A reference to a declaration further down the file becomes
  `Schema.suspend(() => X)`. A reference inside a cycle also gets an explicit `Codec` type, for which the compiler
  writes `$Encoded_X` types. A cycle across files is not supported: `tsc` rejects it with `TS2506`.
- **Generated names start with `$`**, which the language reserves. Effect modules are imported as `$Effect`, `$Schema`
  and so on. The generated code depends only on `effect`.

## Tests

`just test` runs all of them; CI runs the same recipes.

- **Rust tests** cover the scanner, parser, span map, protocol, formatter, and the constructs the compiler rejects
  (`crates/effect_lang_compiler/tests/diagnostics.rs`). `tests/format.rs` formats the fixtures, the examples of the
  documentation and two files of edge cases with several sets of options, and checks that the syntax tree and the
  comments stay the same, that formatting twice changes nothing, and that the compiler reports nothing new.
- **Documentation.** `tests/docs.rs` compiles every example of the specification, the reference and the skill, and
  checks the output fragments and diagnostics written next to it; the specification's
  [Reading the examples](spec.md#reading-the-examples) gives the marks. No command rewrites them, so a change to the
  generated code is a change to the specification.
- **Type fixtures.** `tests/fixtures` must type-check through the content mapper with no errors. Their files follow
  the sections of the specification, each with a test file of the same name. `tests/type-errors/cases.effect` holds
  deliberate mistakes, each marked with the code and column `tsc` must report on its line;
  `tests/type-errors.test.ts` compares the marks with what `tsc` reports.
- **Sections.** Each runtime, diagnostics and type-error test names the sections of the specification it pins in a
  `// spec:` comment, and `tests/docs.rs` checks that every section has the kinds of tests the specification's
  [table](spec.md#sections) asks for.
- **Runtime tests.** Vitest imports the fixtures through the Vite plugin and runs them against Effect 4.
  The Vite plugin adds a hash of the compiler to the key of Vitest's module cache, so a rebuilt compiler is not
  answered with output cached from an older one.
- **Grammar.** `just grammar-test` parses every fixture and every example of the documentation with the tree-sitter
  grammar and fails on any error node.
- **Agent skill.** `tests/docs.rs` compiles every `effect` code block of the skill and fails on any diagnostic;
  `just check` runs TanStack Intent's validator on it. The skill ships in `@effect-lang/core` because Intent finds
  skills in dependencies of dependencies, and every adapter depends on that package.
- **Library output.** `just example` builds `examples/library` and imports it as a consumer would.
- **Loader cache.** `tests/cache.test.ts` runs programs under Node and Bun in projects with a copy of
  `@effect-lang/core`, whose compiler it replaces with one that throws when it is loaded: a run that hits the cache
  succeeds, and one that misses fails.
- **CLI.** `tests/cli.test.ts` runs `effect-lang` on the programs in `tests/cli` under Node, and under Bun and Deno
  when they are installed. CI installs Bun.

## Limitations

- **TypeScript 7.1 is a release candidate.** The protocol may change before the stable release.
- **Messages are TypeScript's.** Errors mention `Effect<…>` and generator types, because a mapper cannot rewrite them.
- **The editor extensions were built but not tried in the editors.** The VS Code extension packages into a `.vsix`; the
  Zed extension compiles to WebAssembly. Both rely on behaviour checked only at the protocol level: the language server
  answers diagnostics and hover for `.effect` files when external code is allowed.
- **Zed needs the grammar repository.** `editors/zed/extension.toml` points at a commit of this repository, so a new
  grammar reaches Zed only after it is pushed; for local development, use a `file://` URL.
- **The formatter is checked against Oxfmt only on samples.** On TypeScript-compatible code it matched Oxfmt at widths
  from 30 to 100; other code may differ. It does not remove parentheses or quotes around property names.
- **Editors format with the project's compiler.** The VS Code extension loads the workspace's `@effect-lang/core` and
  calls `format`. Zed has no formatting API for extensions, so its
  extension starts `dist/bin/+format-server.js` of the same package, a language server that only formats, and lists it
  before TypeScript's, which does not format `.effect` files.
- **Generated code is readable but not pretty.** `effect-lang emit` shows it as is.
- **Bun reports lines of the generated code.** Bun ignores the source map that a plugin returns
  ([oven-sh/bun#6173](https://github.com/oven-sh/bun/issues/6173)), so its stack traces under `effect-lang` show lines
  of the generated TypeScript. Node and Deno show `.effect` lines.
