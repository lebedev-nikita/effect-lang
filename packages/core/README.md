# @effect-lang/core

[Effect Lang](https://github.com/lebedev-nikita/effect-lang) is a language that compiles to TypeScript with
[Effect](https://effect.website) 4. This package is its toolchain: the compiler, built to WebAssembly, the
`effect-lang` command, the content mapper that lets TypeScript 7.1 type-check `.effect` files, the formatter, and a
skill that teaches the language to coding agents. Vite, Vitest and `vp pack` compile `.effect` modules with
[`@effect-lang/vite-plugin`](https://www.npmjs.com/package/@effect-lang/vite-plugin).

```sh
bun add effect
bun add -d @effect-lang/core typescript@rc
```

Install it as a direct dependency, so that the `effect-lang` command is installed. TypeScript 7.1 is a release
candidate for now, so it installs as `typescript@rc`.

## The effect-lang command

`effect-lang` runs `.effect` programs the way `tsx` runs TypeScript: each `.effect` file is compiled when it loads, and
the output is kept in `node_modules/.cache/effect-lang` for the next run; `EFFECT_LANG_DISABLE_CACHE=1` turns that off.

```sh
effect-lang app.effect [arguments]               # run, without type checking
effect-lang --check app.effect                   # tsc for the nearest tsconfig.json first; stops on any error
effect-lang watch app.effect                     # run again after each change
effect-lang fmt [--check] src                    # format .effect files
effect-lang emit app.effect [--map]              # print the generated TypeScript, and the diagnostics
node --import @effect-lang/core/register app.ts  # Node's own flags, with a TypeScript entry point
```

The program runs under the runtime that runs the command: Node 22.18 or later, `deno run --allow-all`, or Bun
(`bunx --bun effect-lang`). Node and Deno report runtime errors at `.effect` lines; Bun reports lines of the
generated code, because it ignores the source maps of plugins
([oven-sh/bun#6173](https://github.com/oven-sh/bun/issues/6173)). `fmt` takes its options from the project's
Prettier or Oxfmt configuration.

## Type checking

The package is a TypeScript 7.1 [content mapper](https://github.com/DanielRosenwasser/content-mapper-sample): it turns
each `.effect` file into the TypeScript it compiles to, with a map back to the source, so that errors, hover and
completion point at `.effect` lines.

```json
{
  "compilerOptions": {
    "module": "nodenext",
    "strict": true,
    "allowImportingTsExtensions": true,
    "noEmit": true
  },
  "include": ["src"],
  "contentMappers": [{ "package": "@effect-lang/core", "extensions": [".effect"] }]
}
```

Run `tsc --runExternalCode`; the TypeScript language server needs `runExternalCode` in its initialization options.
TypeScript emits no JavaScript for mapped files: that comes from the Vite plugin. For a library, add
`"outputExtensions": { ".effect": ".js" }` to the mapper's entry, so that the declarations are named `.d.ts` and
their imports end in `.js`. The Zed extension formats through `dist/bin/+format-server.js`, a language server that
only formats.

## The compiler

```ts
import { compile, format } from "@effect-lang/core";

const { code, map, diagnostics } = compile(source, "/abs/path/src/users.effect");
const formatted = format(source, "/abs/path/src/users.effect").code;
```

- `compile(source, path, spans?)` gives the generated TypeScript, a source map, and the diagnostics, each with the
  line, the column and the printed form `file:line:column: effectN: message`.
- `format(source, path)` formats with the options of the nearest Prettier or Oxfmt configuration. It gives no
  `code` for a file with syntax errors, and none, with a message in `bug`, when the result would have changed the
  program and not only its layout, which is a bug in the formatter.
- `handle` and `handleFormat` answer the messages of TypeScript's content mapper protocol and of the formatting
  language server.

Paths are absolute. The module reads the `package.json` and configuration files it needs through Node's `fs`.

## Agent skill

The skill is for [TanStack Intent](https://tanstack.com/intent): `npx @tanstack/intent load @effect-lang/core#effect-lang`
prints it.

[Language reference](https://github.com/lebedev-nikita/effect-lang/blob/main/docs/language.md) · [Specification](https://github.com/lebedev-nikita/effect-lang/blob/main/docs/spec.md) · MIT
