# @effect-lang/content-mapper

Lets TypeScript 7.1 type-check [Effect Lang](https://github.com/lebedev-nikita/effect-lang) files: a
[content mapper](https://github.com/DanielRosenwasser/content-mapper-sample) that turns each `.effect` file into the
TypeScript it compiles to, with a map back to the source, so that errors, hover and completion point at `.effect`
lines.

```sh
bun add -d @effect-lang/content-mapper typescript@rc
```

```json
{
  "compilerOptions": {
    "module": "nodenext",
    "strict": true,
    "allowImportingTsExtensions": true,
    "noEmit": true
  },
  "include": ["src"],
  "contentMappers": [{ "package": "@effect-lang/content-mapper", "extensions": [".effect"] }]
}
```

It needs TypeScript 7.1, which is a release candidate for now (`typescript@rc`). Run `tsc --runExternalCode`; the
TypeScript language server needs `runExternalCode` in its initialization options. TypeScript emits no JavaScript for
mapped files: that comes from `@effect-lang/vite-plugin`. For a library, add
`"outputExtensions": { ".effect": ".js" }` to the mapper's entry, so that the declarations are named `.d.ts` and
their imports end in `.js`.

The package also has the formatting language server that the Zed extension starts,
`dist/bin/+format-server.js`.

[Language reference](https://github.com/lebedev-nikita/effect-lang/blob/main/docs/language.md) · [Specification](https://github.com/lebedev-nikita/effect-lang/blob/main/docs/spec.md) · MIT
