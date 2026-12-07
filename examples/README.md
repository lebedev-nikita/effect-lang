# Examples

- [`shop`](shop) is a program. [`shop.effect`](shop/src/shop.effect) declares the data, the errors and the services
  of a small shop, and a `checkout` that uses them; [`memory.effect`](shop/src/memory.effect) implements the services
  as layers; [`main.effect`](shop/src/main.effect) runs a checkout from the command line, and
  [`shop.test.ts`](shop/src/shop.test.ts) tests it with other layers.
- [`library`](library) is a library written in `.effect` files and built with `vp pack` to JavaScript and
  declarations that a TypeScript project imports.

`just example` builds and checks both. After it, run the shop with other arguments from its directory:

```sh
cd examples/shop
bunx effect-lang src/main.effect tea kettle
```
