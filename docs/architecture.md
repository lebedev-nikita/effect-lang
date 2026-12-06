# Architecture

This document is for people who change the Effect Lang compiler or its tools. The language itself is described in the
[language reference](language.md).

TypeScript integration targets TypeScript 7.1 content mappers only. Earlier TypeScript versions are out of scope.

## Components

```
crates/
  effect_lang_compiler/    the language: scanner, parser, lowering to TypeScript, span map, formatter
  effect_lang_mapper/      the content mapper protocol: one JSON-RPC request in, one response out
  effect_lang_wasm/        WebAssembly exports for JavaScript hosts: `handle` for the mapper, `compile` for bundlers
  effect_lang_cli/         `effect-lang emit` and `effect-lang fmt`
packages/
  wasm/            the compiler built by `just wasm` (generated, not committed)
  content-mapper/  the process TypeScript starts; it only frames messages for `handle`
  vite-plugin/     compiles `.effect` modules for Vite, `vp pack` and Vitest
editors/
  vscode/          language id, TextMate grammar, content mapper registration
  zed/             language definition and the TypeScript 7 language server
  tree-sitter-effect/ the grammar for Zed, extending tree-sitter-typescript
examples/library/  a library built from `.effect` files
tests/             fixtures type-checked by `tsc` and run by Vitest
```

All language logic is in `effect_lang_compiler`, which has no dependencies. Everything else is an adapter. The compiler runs as
WebAssembly in both JavaScript hosts, so one artifact serves every platform.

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

## Compiler

1. **Scanner** (`scanner.rs`). TypeScript tokens. Every `>` is its own token so that nested type arguments close; the
   parser joins adjacent ones into operators.
2. **Parser** (`parser.rs`). Recursive descent for statements and precedence climbing for expressions. It applies the
   newline rules, which depend on the innermost bracket. Types are not parsed structurally but skipped as a type-shaped
   token run and copied; only field types of data declarations are parsed into `FieldTy`. After a statement that fails
   to parse, it skips to the next line at the same depth and continues.
3. **Lowering** (`lower.rs`). Produces `Code`: pieces that are copied from the source, synthesized, or synthesized and
   mapped onto a source span. Expressions, identifiers and types are copied so that hover, completion and rename work
   on the original text.
4. **Rendering** (`code.rs`). Turns `Code` into text, the content mapper span map, and a version 3 source map.

### Rules the lowering follows

- **Every check needs a place to report.** The exhaustiveness check of `match` is mapped onto `match`; the argument of
  `await` and the `try` marker onto the keyword; the `satisfies` checks of a partial `fn` signature onto the result
  type and onto `throws` or `uses`. A `fn` that returns a value on some paths and can run off its end gets a final
  `return` mapped onto its closing brace, so that `noImplicitReturns` has nothing to report on the generated function,
  which has no place in the source.
- **Nothing is mapped twice.** A copy of source text that already has a mapping is either unmapped or mapped onto a
  different span, because TypeScript ignores overlapping originals. The real keyword is emitted unmapped when a check
  uses it as an anchor.
- **Evaluation order is kept.** When an operand needs statements, such as a `match` used as an argument, earlier
  operands move into temporaries first. A right operand of `&&`, `||` or `??` that needs statements runs only when the
  operator would evaluate it.
- **Nested generators report how they ended.** `try`, `catch`, `scope` and blocks with `defer` become nested
  generators. When a `return`, `break` or `continue` leaves one, its completions become `{ $v }`, `{ $r }`, `{ $b }`
  or `{ $c }`, and the enclosing code checks them. A generator that is the function's result (`return try { … }`) or
  its last statement passes `return` through and needs none of this.
- **Assignments inside a nested generator are made visible.** TypeScript does not see that a closure assigned a
  variable, so it would report a `let` assigned in every `catch` as unassigned. After a nested generator, each outer
  variable it assigns is reassigned as `x = $read(() => x)`.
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
  (`crates/effect_lang_compiler/tests/diagnostics.rs`). One test checks that formatting changes only whitespace in the
  generated code.
- **Type fixtures.** `tests/fixtures` must type-check through the content mapper with no errors.
  `tests/type-errors` holds deliberate mistakes; `tests/type-errors.test.ts` asserts the line and column of each.
- **Runtime tests.** Vitest imports the fixtures through the Vite plugin and runs them against Effect 4.
- **Grammar.** `just grammar-test` parses every fixture with the tree-sitter grammar and fails on any error node.
- **Library output.** `just example` builds `examples/library` and imports it as a consumer would.

## Limitations

- **TypeScript 7.1 is a release candidate.** The protocol may change before the stable release.
- **Messages are TypeScript's.** Errors mention `Effect<…>` and generator types, because a mapper cannot rewrite them.
- **The editor extensions were built but not tried in the editors.** The VS Code extension packages into a `.vsix`; the
  Zed extension compiles to WebAssembly. Both rely on behaviour checked only at the protocol level: the language server
  answers diagnostics and hover for `.effect` files when external code is allowed.
- **Zed needs the grammar repository.** `editors/zed/extension.toml` points at a commit of this repository. While the
  repository is private, use a `file://` URL for local development.
- **The formatter only changes whitespace.** It does not break long lines or join short ones.
- **Generated code is readable but not pretty.** `effect-lang emit` shows it as is.
