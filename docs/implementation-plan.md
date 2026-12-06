# Implementation plan

This plan is for whoever implements the language described in the [language reference](language.md). It fixes the
architecture, the integration points that were checked against real tools, and the order of work.

TypeScript integration targets TypeScript 7.1 content mappers only. Earlier TypeScript versions are out of scope.

## What TypeScript 7.1 provides

A content mapper is an external process that turns a non-TypeScript file into virtual TypeScript plus a map back to the
original text. TypeScript type-checks the virtual text and reports results at the original positions.

Sources: the [7.1 beta announcement](https://devblogs.microsoft.com/typescript/announcing-typescript-7-1-beta/), the
[implementing pull request](https://github.com/microsoft/typescript-go/pull/4712), the protocol schema shipped in the
package at `typescript/schemas/contentmapper.schema.json`, and the
[official sample](https://github.com/DanielRosenwasser/content-mapper-sample).

### Checked with a throwaway mapper on `typescript@7.1.1-rc`

- **Configuration** is a top-level `contentMappers` array in `tsconfig.json`, next to `compilerOptions`:
  `{ "package": "…", "extensions": [".effect"] }`, with optional `include`, `options` and `outputExtensions`.
- **The mapper package** declares its command in `package.json` under `typescript.contentMapper.exec`, for example
  `["node", "./dist/+mapper.js"]`.
- **Transport** is JSON-RPC 2.0 over stdio with `Content-Length` framing. TypeScript sends every request; ids are
  strings; `transform` requests for several files arrive before earlier ones are answered.
- **Methods** are `initialize`, `openProject`, `transform` and `closeProject`. `transform` receives the file name and
  content and returns `{ text, extension, mappings, diagnostics }`.
- **Mappings** are tuples `[virtualStart, virtualLength, originalStart, originalLength, kind]`. Kind `0` is verbatim
  text, `1` is an atom (a rewritten span), `2` is an alias (an atom whose original text is shown in messages).
- **Type errors** in mapped spans are reported at the original line and column of the `.effect` file. A `.ts` file can
  import from `./x.effect` and gets its types.
- **Errors in unmapped virtual code** are still reported, with a note that the location has no counterpart in the
  original file.
- **Mapper diagnostics** are reported with the mapper's own prefix, for example `tse1001`. TypeScript still parses the
  returned text, so a mapper that reports a syntax error must not also return broken TypeScript.
- **`--runExternalCode`** is required on the command line. Without it, `tsc` reports `TS18068`.
- **No JavaScript is emitted for mapped files.** With `declaration`, `greet.effect` produces `greet.d.effect.ts`, and
  the import in emitted JavaScript stays `./greet.effect`.
- **`outputExtensions: { ".effect": ".js" }`** together with `rewriteRelativeImportExtensions` changes this to
  `greet.d.ts` and rewrites the import to `./greet.js`. The file `greet.js` itself must come from our own tooling.
- **`TS_CONTENT_MAPPER_DEBUG=1`** prints the JSON-RPC traffic.
- **The emitted TypeScript is erasable.** Node runs the generated module directly, so any type stripper can produce the
  JavaScript.
- **The language server works outside VS Code.** `tsc --lsp --stdio`, driven by a minimal LSP client with
  `initializationOptions: { "runExternalCode": true }`, returns diagnostics and hover for a `.effect` file at the
  original positions. Without that option it returns nothing for mapped files.

### Taken from the pull request description, not checked

- One mapper process serves many projects and is reused by package name and version.
- A build is considered up to date by package name, version, `options` and the compiler options named in the manifest.
  Editing the mapper without bumping its version requires `--force`.
- After five failures in a project, TypeScript stops using the mapper.
- Editor features map through the same spans. Edits such as rename are written back only through verbatim spans.
- Diagnostics cannot be filtered or rewritten by the mapper.
- A VS Code extension registers the file extension through `registerContentMappers` from `typescript/vscode`.

### Consequences

1. **Two outputs from one compiler.** The content mapper serves `tsc` and editors. JavaScript comes from a bundler
   plugin that runs the same compiler and lets the bundler strip types.
2. **Copy, do not regenerate.** Expressions, identifiers and types are copied from the source as verbatim spans so that
   hover, completion and rename work. Only keywords and structure are rewritten.
3. **Every synthesized check needs a target.** A check that can fail, such as the boolean-condition check, is mapped as
   an atom onto the source it checks. Code that cannot fail stays unmapped.
4. **Raw TypeScript messages.** Errors mention `Effect<…>` and generator types. Alias spans improve names, but messages
   cannot be rewritten.
5. **The transform must be pure and fast.** It gets one file's text and no project state.

## Architecture

```
packages/
  compiler/        pure: compile(source, options) -> { code, segments, diagnostics }
  content-mapper/  stdio JSON-RPC server around the compiler
  vite-plugin/     .effect -> TypeScript + source map for Vite, Rolldown and Vitest
  cli/             `tse emit <file>` to print the generated TypeScript
editors/
  vscode/          language id, TextMate grammar, content mapper registration
  zed/             language definition that attaches the TypeScript language server
  tree-sitter-tse/ grammar for highlighting in Zed
```

Only `compiler` contains language logic. The other packages are adapters and must stay thin.

### Compiler stages

1. **Scanner.** TypeScript tokens plus the TSE additions: postfix `!` and leading-dot variants. It records newlines
   but does not interpret them. Template literals and the regex-versus-division ambiguity need the usual scanner modes.
2. **Parser.** A hand-written recursive-descent parser for declarations and statements, with a precedence-climbing
   parser for the TypeScript expression grammar. It applies the newline rules, which depend on the enclosing bracket.
   Types are not parsed structurally: a type is scanned as a balanced token run and copied. The only types parsed
   structurally are field types in `struct`, `enum`, `error` and `type`.
3. **Lowering.** Turns TSE constructs into the shapes listed under "What the compiler emits" in the language reference.
   The difficult part is generator boundaries, described below.
4. **Printer.** Writes TypeScript and records, for every piece of output, whether it is verbatim, an atom, an alias or
   synthesized. One recording feeds both the content-mapper span map and a standard source map for the bundler.

Known hard spots in the parser:

- arrow functions versus parenthesized expressions, and generic calls versus comparisons;
- `as` and `satisfies` followed by a type;
- block versus object literal;
- the end of a result type in an `fn` header, where `{` may start an object type or the body and `throws` and `uses`
  are also valid type names. The type scanner has to track whether it expects an operand.

Lowering also has to:

- **Keep evaluation order.** When an operand needs statements, such as an `if … else` used as an argument, earlier
  operands are moved into temporaries first.
- **Order data declarations.** `struct`, `enum`, `error` and schema-backed `type` become constants and classes that
  reference each other at module load, so they are emitted in dependency order regardless of source order.
- **Break cycles.** A reference that closes a cycle inside the file is emitted as `Schema.suspend` with an explicit
  type. That type names the encoded form, so the compiler also generates an `Encoded` interface for each declaration in
  the cycle. Checked for a self-referencing struct and for two structs that refer to each other. A cycle that spans
  files is not supported: the compiler cannot see it, and `tsc` rejects the generated code with `TS2506`.

### Generator boundaries

`try`, `catch`, `scope` and any block containing `defer` compile to a nested generator. Code inside them cannot
`return` from the enclosing function directly, so lowering wraps results in marker objects (`{ $value }`,
`{ $return }`) that the enclosing function inspects. A block in tail position needs no marker. `break` and `continue`
that target a loop outside the boundary need the same treatment.

The body of `for … par` is also a nested generator, but the language rejects `return` and `break` there, so it needs no
markers. Plain `if`, `match` and sequential loops stay in the enclosing generator.

### Naming

Generated identifiers start with `$`, a prefix the language reserves. Effect modules are imported under aliases
(`$Effect`, `$Schema`) so they cannot collide with user imports. The generated code depends only on `effect`; there is
no TSE runtime package.

## Tooling

The stack follows the repository conventions: TypeScript 7.1, Bun workspaces, Vite+ for checks, tests and packaging,
Just for commands, mise for tools outside the package manager, and Effect 4.

- `compiler` is pure functions with no dependencies.
- `content-mapper` and `cli` use Effect for I/O and Effect Schema for validating protocol messages.
- The mapper's `exec` uses `node`, not `bun`, because it runs on every user's machine.
- TypeScript is pinned to `7.1.1-rc` until 7.1 is released.

## Milestones

Each milestone ends with fixtures that type-check through the content mapper and run through the bundler plugin.

1. **Scaffold.** Workspace, strict TypeScript configuration, checks and CI.
2. **Walking skeleton.** `fn`, `!`, `const`, calls, last-expression values and `return`, through all four packages.
   Exit criteria: a fixture project with one `.effect` and one `.ts` file passes `tsc --runExternalCode`, reports a
   deliberate type error at the right position, and runs under the test runner.
3. **Expressions and control flow.** The full expression grammar, `if`, loops, boolean conditions, `==`, `match` on
   literals, block values, and rejection of removed syntax.
4. **Errors.** `throw`, `panic`, `await`, `await.signal`, the `try` marker, `try … catch` with all arm forms, and
   `return` across generator boundaries.
5. **Data.** `struct`, `enum`, `error`, schema-backed `type`, variants, `is`, and `match` on variants.
6. **Services.** `service`, `layer`, signatures with `throws` and `uses`, and function-level `.pipe`.
7. **Resources and concurrency.** `defer`, `release`, `scope`, `for … par` and `par(…)`.
8. **Editors.** The VS Code extension, and the Zed extension with its tree-sitter grammar. Exit criteria: in both
   editors a `.effect` file is highlighted and shows type errors, hover and go-to-definition.
9. **Publishing.** Source maps, `tse emit`, and library output using `outputExtensions`.
10. **Hardening.** Error positions for every construct, and a formatter.

## Testing

- **Golden tests.** `.effect` input against a snapshot of the generated TypeScript.
- **Type fixtures.** Small projects run through `tsc --runExternalCode`; tests assert diagnostic positions and snapshot
  the emitted declarations, which captures the inferred types.
- **Runtime tests.** Fixtures executed through the bundler plugin against Effect 4.
- **Protocol tests.** The mapper process is spawned and driven with framed messages, including concurrent requests and
  malformed input.
- **Documentation examples.** The complete programs in the language reference are compiled and type-checked in CI.
  Most examples there are fragments and are covered by golden tests instead.

## Risks

- **TypeScript 7.1 is a release candidate.** The protocol may change before the stable release.
- **The parser is the largest piece of work.** Copying types as token runs keeps it bounded, but the expression grammar
  is still all of TypeScript's.
- **Zed is checked only at the protocol level.** The language server serves mapped files to any client, but the Zed
  extension itself was not built. Zed highlights with tree-sitter, so it needs a grammar that VS Code does not.
- **Publishing a library needs two tools:** `tsc` for declarations and the bundler plugin for JavaScript.
