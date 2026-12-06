<img src="assets/icon.svg" width="64" height="64" alt="">

# TSE

TSE is a language that compiles to TypeScript with [Effect](https://effect.website) 4. It keeps TypeScript's
expressions, types and npm packages, and replaces the generators, `pipe` chains and class boilerplate of Effect code
with keywords.

```ts
service Users {
  fn find(id: string): User throws NotFound
}

fn greeting(id: string) {
  const user = try { Users.find(id)! } catch .NotFound {
    return "hello, stranger"
  }
  `hello, ${user.name}`
}
```

TypeScript infers `greeting` as `(id: string) => Effect<string, never, Users>`.

TSE is an unofficial prototype and a proposal to the Effect team. It is not affiliated with or endorsed by Effect.
Source files use the `.effect` extension to show what an official format could look like; the idea and the extension
are theirs to take.

## Status

The language is designed but not implemented. There is nothing to install yet.

- [Language reference](docs/language.md): the syntax, with examples and the TypeScript each construct compiles to.
- [Implementation plan](docs/implementation-plan.md): the architecture, the TypeScript 7.1 content mapper integration,
  and the order of work.
