<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/icon-dark.svg">
  <img src="assets/icon.svg" width="64" height="64" alt="">
</picture>

# Effect Lang

[![npm](https://img.shields.io/npm/v/@effect-lang/core)](https://www.npmjs.com/package/@effect-lang/core)
[![CI](https://github.com/lebedev-nikita/effect-lang/actions/workflows/ci.yml/badge.svg)](https://github.com/lebedev-nikita/effect-lang/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

Effect Lang is a language that compiles to TypeScript with [Effect](https://effect.website) 4. It keeps TypeScript's
expressions, types and npm packages, and replaces the generators, `pipe` chains and class boilerplate of Effect code
with keywords.

```ts
error NotFound { id: string }

struct User {
  id: string
  name: string
}

service Users {
  fn find(id: string): User throws NotFound
}

layer UsersMemory: Users {
  const users = new Map([["1", new User({ id: "1", name: "Ann" })]])

  fn find(id) {
    const user = users.get(id)
    if (!user) { throw new NotFound({ id }) }
    return user
  }
}

fn greeting(id: string) {
  const user = try { Users.find(id)! } catch .NotFound {
    return "hello, stranger"
  }
  return `hello, ${user.name}`
}
```

The same module written by hand:

```ts
import { Context, Effect, Layer, Schema } from "effect"

class NotFound extends Schema.TaggedError<NotFound>()("NotFound", { id: Schema.String }) {}

class User extends Schema.Class<User>("User")({
  id: Schema.String,
  name: Schema.String,
}) {}

class Users extends Context.Service<Users, {
  find(id: string): Effect.Effect<User, NotFound>
}>()("app/Users") {}

const UsersMemory = Layer.effect(
  Users,
  Effect.gen(function* () {
    const users = new Map([["1", new User({ id: "1", name: "Ann" })]])

    const find = Effect.fn("Users.find")(function* (id: string) {
      const user = users.get(id)
      if (!user) { return yield* new NotFound({ id }) }
      return user
    })

    return Users.of({ find })
  }),
)

const greeting = Effect.fn("greeting")(function* (id: string) {
  const users = yield* Users
  const user = yield* users.find(id).pipe(
    Effect.catchTag("NotFound", () => Effect.succeed(undefined)),
  )
  if (!user) { return "hello, stranger" }
  return `hello, ${user.name}`
})
```

In both, TypeScript infers `greeting` as `(id: string) => Effect<string, never, Users>`. The compiler only rewrites the
keywords into Effect code and knows no types; TypeScript 7.1 checks the result and reports errors, hover and
completion at the lines of the `.effect` file.

![A .effect file in VS Code, where hovering a service method shows the type TypeScript infers for it](assets/vscode.png)

Effect Lang is an unofficial prototype and a proposal to the Effect team. It is not affiliated with or endorsed by
Effect. Source files use the `.effect` extension to show what an official format could look like; the idea and the
extension are theirs to take.

## Quick start

Install Effect, the toolchain and TypeScript 7.1, which is `typescript@rc` until it is released:

```sh
bun add effect
bun add -d @effect-lang/core typescript@rc
```

Name the package as a content mapper in `tsconfig.json`, so that TypeScript type-checks `.effect` files:

```json
{
  "compilerOptions": {
    "module": "nodenext",
    "strict": true,
    "allowImportingTsExtensions": true,
    "noEmit": true
  },
  "contentMappers": [{ "package": "@effect-lang/core", "extensions": [".effect"] }]
}
```

Write `hello.effect`:

```ts
import { Effect } from "effect"

error Empty {}

fn greet(name: string) {
  if (name === "") { throw new Empty({}) }
  return `hello, ${name}`
}

fn main(names: string[]) {
  for (const name of names) {
    const line = try { greet(name)! } catch .Empty { "hello, whoever you are" }
    console.log(line)
  }
}

Effect.runPromise(main(["Ann", ""]))
```

Type-check it and run it:

```sh
bunx effect-lang --check hello.effect
```

```
hello, Ann
hello, whoever you are
```

## Documentation

- [Language reference](docs/language.md): the syntax, with examples.
- [Specification](docs/spec.md): what each construct compiles to, which errors it gives, and the tests that pin it.
- [Examples](examples): a program with services, layers and typed errors, and a library built from `.effect` files.
- [Architecture](docs/architecture.md): how the compiler and its tools fit together, and what is not done.

## Tools

`@effect-lang/core` is the compiler, the `effect-lang` command, the content mapper, the formatter and an agent skill.
`@effect-lang/vite-plugin` is needed only to build or test with Vite.

### Type checking

With the content mapper in `tsconfig.json`, `tsc --runExternalCode` checks `.effect` files along with the project's
TypeScript. [`@effect-lang/core`](packages/core/README.md#type-checking) describes the options for a library that
emits declarations.

### Running programs

`effect-lang app.effect` runs a program the way `tsx` runs TypeScript: each `.effect` file is compiled in memory when
it loads. It runs under the runtime that runs the command: Node 22.18 or later, Deno or Bun.

```sh
effect-lang app.effect [arguments]               # without type checking
effect-lang --check app.effect                   # tsc first, through the content mapper
effect-lang watch app.effect                     # again after each change
effect-lang emit app.effect                      # print the generated TypeScript
node --import @effect-lang/core/register app.ts  # a TypeScript entry point that imports .effect files
```

Under Bun, stack traces show lines of the generated code, because Bun ignores the source maps of plugins
([oven-sh/bun#6173](https://github.com/oven-sh/bun/issues/6173)).

### Vite, Vitest and Vite+

Add the plugin to `vite.config.ts`, and TypeScript and test files can import `.effect` modules. For `vp pack`, list it
under `pack.plugins` as well.

```sh
bun add -d @effect-lang/vite-plugin
```

```ts
import effectLang from "@effect-lang/vite-plugin";
import { defineConfig } from "vite";

export default defineConfig({ plugins: [effectLang()] });
```

### Editors

The extensions highlight and format `.effect` files and run the project's TypeScript 7 language server on them. They
are not published yet:

- **VS Code**: install the `.vsix` that `just vscode` builds, next to the
  [TypeScript 7 extension](https://marketplace.visualstudio.com/items?itemName=TypeScriptTeam.native-preview).
- **Zed**: install `editors/zed` as a dev extension.

### Formatting

`effect-lang fmt <files or directories>` formats `.effect` files in the style of Prettier, and both editor extensions
format with the project's `@effect-lang/core`. To turn that off, set `effectLang.format.enable` to `false` in VS Code,
or add `"language_servers": ["!effect-lang-format", "..."]` to the `Effect Lang` language settings in Zed. The
formatter checks that its result is the same program; if it is not, which is a bug in the formatter, it leaves the
file as it is and says where the result would differ.

There is no configuration file of its own. `printWidth`, `tabWidth`, `useTabs`, `semi`, `singleQuote` and
`trailingComma` come from the nearest Oxfmt or Prettier configuration, including Vite+'s `fmt` block and `overrides`
for `*.effect`. A JavaScript or TypeScript configuration is read only where its options are literals;
`effect-lang fmt` warns about the rest, such as `...shared`. An option the configuration does not set keeps its
default: no semicolons, double quotes, trailing commas everywhere, and a width of 80 with Prettier or 100 otherwise.

### Coding agents

`@effect-lang/core` ships an Agent Skill for [TanStack Intent](https://tanstack.com/intent) that teaches the language
from scratch. `npx @tanstack/intent install` adds loading guidance to `AGENTS.md`, and
`npx @tanstack/intent load @effect-lang/core#effect-lang` prints the skill.

## Status

The compiler, the TypeScript integration, the Vite plugin, the `effect-lang` command and the editor extensions work.
Type checking relies on content mappers from TypeScript 7.1, which is still a release candidate. The
[architecture](docs/architecture.md#limitations) lists what is not done.

## Contributing

[CONTRIBUTING.md](CONTRIBUTING.md) describes how to build the repository and what a change needs.
