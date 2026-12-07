# @effect-lang/cli

The `effect-lang` command for [Effect Lang](https://github.com/lebedev-nikita/effect-lang): runs `.effect` programs the
way `tsx` runs TypeScript, and formats and prints `.effect` files. Each `.effect` file is compiled in memory when it
loads.

```sh
bun add -d @effect-lang/cli
bun add effect
```

```sh
effect-lang app.effect [arguments]       # run, without type checking
effect-lang --check app.effect           # tsc for the nearest tsconfig.json first; stops on any error
effect-lang watch app.effect             # run again after each change
effect-lang fmt [--check] src            # format .effect files
effect-lang emit app.effect [--map]      # print the generated TypeScript
node --import @effect-lang/cli app.ts    # Node's own flags, with a TypeScript entry point
```

The program runs under the runtime that runs the command: Node 22.18 or later, `deno run --allow-all`, or Bun
(`bunx --bun effect-lang`). Node and Deno report runtime errors at `.effect` lines; Bun reports lines of the
generated code, because it ignores the source maps of plugins
([oven-sh/bun#6173](https://github.com/oven-sh/bun/issues/6173)). `--check` needs TypeScript 7.1 and
`@effect-lang/content-mapper` in the project.

[Language reference](https://github.com/lebedev-nikita/effect-lang/blob/main/docs/language.md) · [Specification](https://github.com/lebedev-nikita/effect-lang/blob/main/docs/spec.md) · MIT
