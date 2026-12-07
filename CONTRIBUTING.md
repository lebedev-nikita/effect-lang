# Contributing

Issues and pull requests are welcome. Effect Lang is a prototype, so a change to the language is best discussed in an
issue first.

## Build

You need [Rust](https://rustup.rs), [Vite+](https://viteplus.dev) and [mise](https://mise.jdx.dev), which installs
the other pinned tools:

```sh
mise install
rustup target add wasm32-unknown-unknown wasm32-wasip2
just install
just test
```

`just` lists the other recipes: `emit` prints the TypeScript generated for a file, `fmt` formats the repository's
`.effect` files, `vscode` packages the VS Code extension, and `example` builds and runs the examples.

## Make a change

- [AGENTS.md](AGENTS.md) lists what a change needs: which documents and tests go with it, and what to rebuild. It is
  written for coding agents and applies to people as well.
- [The architecture](docs/architecture.md) describes the compiler and its tools; read it before changing them.
- [The specification](docs/spec.md) is the contract of the language. A change to a construct starts in its section
  there.

Before opening a pull request, run `just check` and `just test`. CI also runs the recipes listed in
[its workflow](.github/workflows/ci.yml).
