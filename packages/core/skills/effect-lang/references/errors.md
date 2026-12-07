# Reading `tsc` errors

`tsc` checks the TypeScript that the compiler generates and reports each error at the matching place in the
`.effect` file. The messages are TypeScript's, so they speak of the generated code: `Effect<A, E, R>` is the result
`A`, the typed errors `E` and the required services `R` of an effect, and `never` means "none".

| Message                                                                                                                                       | Where                                          | Cause and fix                                                                                                                                                                 |
| --------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `TS2488: Type '{ "'!' expects an effect, but got": Promise<number>; }' must have a '[Symbol.iterator]()' method`                              | at the `!`                                     | `!` runs only effects. For a promise write `await x`; for an `Option` or a `Result` write `Effect.fromOption(x)!` or `Effect.fromResult(x)!`; for a plain value drop the `!`. |
| `TS2769: No overload matches this call`                                                                                                       | at `await x`                                   | `await` takes only promises. For an effect write `x!`.                                                                                                                        |
| `TS2345: Argument of type '{ readonly _tag: "Cash"; }' is not assignable to parameter of type 'never'`                                        | at `match`                                     | A variant has no arm. Add it, or add `_ =>`.                                                                                                                                  |
| `TS1360: Type '(…) => Effect<…, Timeout, never>' does not satisfy the expected type '(...args: never) => Effect<unknown, NotFound, unknown>'` | at the `throws` or `uses` type                 | The body fails with or uses something the signature does not list. Add it, or handle it with `catch`.                                                                         |
| `TS1360: … Effect<string \| undefined, …> does not satisfy … Effect<string, unknown, unknown>`                                                | at the result type                             | Some path of the body ends without `return`.                                                                                                                                  |
| `TS2345: Argument of type 'number' is not assignable to parameter of type 'string'`                                                           | at a `return` value                            | The value does not match the declared result type.                                                                                                                            |
| `TS2322: Type '(id: string) => Effect<number, …>' is not assignable to type '(id: string) => Effect<string, NotFound, never>'`                | at a layer method                              | The method does not match the service's signature.                                                                                                                            |
| `TS2741: Property 'count' is missing in type …`                                                                                               | at the closing `}` of a layer                  | The layer does not implement every method of the service.                                                                                                                     |
| `… Type 'Users' is not assignable to type 'never'`                                                                                            | at `Effect.runPromise` or another run          | The program needs a service that no provided layer gives. Provide one with `Effect.provide`.                                                                                  |
| `TS2322` on a field of `new X({ … })`                                                                                                         | at the field                                   | The value does not match the field type of the `struct` or `error`.                                                                                                           |
| `TS1360: Type '{ "'!' is missing, so this effect never runs": Effect<…> }' does not satisfy the expected type 'void'`                         | at a call statement                            | The call returns an effect that never runs. Add `!`.                                                                                                                          |
| `TS1360: Type '"NotFoud"' does not satisfy the expected type '"NotFound"'`                                                                    | at a `catch` tag                               | The tag is misspelled, or the `try` block cannot fail with it (`'never'`: it cannot fail at all).                                                                             |
| `TS2367: This comparison appears to be unintentional because the types '"Csh"' and '"Cash"' have no overlap`                                  | at a `match` pattern                           | The pattern names a variant or literal that the value cannot have.                                                                                                            |
| `TS2322: Type '"Cahs"' is not assignable to type '"Card" \| "Cash"'`                                                                          | at a short variant                             | The variant name is misspelled.                                                                                                                                               |
| `TS2820: Type '"Csh"' is not assignable to type '"Card" \| "Cash"'. Did you mean '"Cash"'?`                                                   | at a variant after `is` with `\|`              | The value cannot have that tag.                                                                                                                                               |
| `TS2416: Property 'message' in type 'Declined' is not assignable to the same property in base type …`                                         | at a `message` getter                          | The getter must return a `string`.                                                                                                                                            |
| `TS2339: Property 'id' does not exist on type 'NotFound \| Timeout'`                                                                          | at a field of a binding shared by several tags | The binding covers every tag of the arm; use only what all of them have, or give the tags arms of their own.                                                                  |
| `TS7022: 'f' implicitly has type 'any' …`, with `TS7024` at `fn`                                                                              | at a recursive `fn`                            | Give the `fn` the full signature: `: A throws E uses R`, with `never` for none.                                                                                               |
| `TS2339: Property 'extra' does not exist on type …`                                                                                           | at a layer method's `fn`                       | The imported service has no such method; a helper is `const helper = fn (…) { … }`. For a service of the same file the compiler reports this itself.                          |
| `TS2322: Type '() => Effect<number, never, Log>' is not assignable to type '() => Effect<number, never, never>'`                              | at a layer method                              | The method uses a service its signature does not list. Get the service in the layer body (`const log = Log!`).                                                                |
| `TS2552: Cannot find name 'Schema'. Did you mean '$Schema'?`                                                                                  | anywhere                                       | Import the module from `effect`; names starting with `$` belong to the compiler.                                                                                              |

Many messages end with `Consider adding 'undefined' to the types of the target's properties`; that hint comes from
`exactOptionalPropertyTypes` and is unrelated to the error.

While any `.effect` file has a compiler diagnostic (`effect1001` to `effect1006`), `tsc` prints only those diagnostics
and no type errors in any file.

An error reported "in virtual code produced by the content mapper" with no location in the file is a gap in the
compiler's map. Print the generated code (see "Check the work" in the skill) and find the construct around the reported
line there.

## What the compiler emits

Knowing the output helps to read an error that mentions it.

| Effect Lang                                   | TypeScript with Effect 4                                                                           |
| --------------------------------------------- | -------------------------------------------------------------------------------------------------- |
| `fn f(a) { … }`                               | `const f = Effect.fn("f")(function*(a) { … })`                                                     |
| `fn (a) { … }`                                | `Effect.fnUntraced(function*(a) { … })`                                                            |
| `e!`                                          | `yield* $run(e)`; `$run` returns `e` and only checks that it is an effect                          |
| `await p`                                     | `yield* Effect.tryPromise((signal) => p)`                                                          |
| `try call()`                                  | `yield* Effect.try(() => call())`                                                                  |
| `throw e`                                     | `return yield* Effect.fail(e)`                                                                     |
| `panic(x)`                                    | `yield* Effect.die(x)`; in a plain function `$panic(x)`, an exception that every `catch` passes on |
| `try { … } catch .A { … }`                    | A nested `Effect.gen` piped through `Effect.catch` with `Predicate.isTagged`                       |
| `defer s`                                     | `Effect.scopedWith` around the enclosing block, and `Scope.addFinalizer`                           |
| `const x = a release r`                       | `yield* Effect.acquireRelease(a, (x) => Effect.orDie(r))`                                          |
| `scope { … }`                                 | `yield* Effect.scoped(Effect.gen(…))`                                                              |
| `for (…) par n { … }`, `each (…) par n { … }` | `yield* Effect.forEach(xs, …, { concurrency: n })`                                                 |
| `par(a, b)`                                   | `Effect.all([a, b], { concurrency: "unbounded" })`                                                 |
| A signature with result, `throws` and `uses`  | `Effect.fn.Return<A, E, R>`; a partial one becomes `satisfies` checks                              |
| `struct`, `error`, `enum`                     | `Schema.Class`, `Schema.TaggedError`, `Schema.TaggedUnion` with a constructor per variant          |
| `service S { … }`                             | `Context.Service` with a static method per service method                                          |
| `layer L: S { … }`                            | `Layer.effect(S, Effect.gen(…))` ending in `return S.of({ …methods })`                             |
| `x is .T`, `.T({ a })`                        | `x._tag === "T"`, `{ _tag: "T", a }`                                                               |
| `x is .A \| .B`                               | `$is(x, ["A", "B"])`, a type guard defined in the file                                             |
| `match`                                       | An `if` chain that ends in `Function.absurd(x)`                                                    |

Generated names start with `$`, such as `$Effect` or `$1`; they belong to the compiler.
