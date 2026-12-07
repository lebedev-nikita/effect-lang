# Effect idioms

How code written with Effect in TypeScript reads in Effect Lang.

| Effect TypeScript                                                                              | Effect Lang                                                                   |
| ---------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------- |
| `yield* x`                                                                                     | `x!`                                                                          |
| `Effect.gen(function* () { … })` as a value, a helper used once                                | `fn () { … }()`                                                               |
| `Effect.fn("load")(function* (a) { … }, f)`                                                    | `fn load(a) { … }.pipe(f)`; the span's name is the identifier                 |
| `Effect.fnUntraced(function* (a) { … })`                                                       | `const load = fn (a) { … }`                                                   |
| A span named other than the function                                                           | `fn (a) { … }.pipe(Effect.withSpan("load user"))`                             |
| `Effect.succeed(x)`, `Effect.sync(() => f())` inside a generator                               | `x`, `f()`                                                                    |
| `Effect.map`, `Effect.flatMap`, `Effect.tap`                                                   | Statements, one after another                                                 |
| `Effect.all([a, b])`                                                                           | `const x = a!` and `const y = b!`, which run one after the other              |
| `Effect.all([a, b], { concurrency: "unbounded" })`                                             | `const [x, y] = par(a, b)!`                                                   |
| `return yield* new E(…)`, `Effect.fail(e)`                                                     | `throw new E(…)`                                                              |
| `Effect.die(x)`                                                                                | `panic(x)`                                                                    |
| `Effect.catchTag("A", f)`, `Effect.catchTags({ A, B })`                                        | `try { x! } catch .A { … } catch (e: .B) { … }`                               |
| `Effect.mapError`                                                                              | `catch (e: .A) { throw new B({ cause: e }) }`                                 |
| `Effect.catch(f)`                                                                              | `catch (e) { … }`, which also catches exceptions                              |
| `Effect.ignore`                                                                                | `try { x! } catch (e) {}`                                                     |
| `Effect.tryPromise({ try, catch })`                                                            | `try { await p } catch ({ cause }: .UnknownError) { throw new E({ cause }) }` |
| `Effect.try({ try, catch })`                                                                   | `try { try f() } catch ({ cause }: .UnknownError) { throw new E({ cause }) }` |
| `Effect.promise(() => p)`, where a rejection is a defect                                       | The same, `Effect.promise(() => p)!`; `await p` fails with `UnknownError`     |
| `x.pipe(Effect.timeout(d), Effect.catchTag("TimeoutError", f))`                                | `try { x.pipe(Effect.timeout(d))! } catch .TimeoutError { … }`                |
| `Effect.forEach(xs, f)`                                                                        | `each (const x of xs) { f(x)! }`                                              |
| `Effect.forEach(xs, f, { concurrency: n })`                                                    | `each (const x of xs) par n { f(x)! }`                                        |
| `Effect.forEach(xs, f, { discard: true })`                                                     | `for (const x of xs) { f(x)! }`, or `for … par n`                             |
| `Effect.filter(xs, p)`                                                                         | `each` with `continue`                                                        |
| `Effect.ensuring(e)`                                                                           | `defer e!`, which runs when the `fn` exits                                    |
| `Effect.addFinalizer(f)` for the caller's scope                                                | `release` after a `const`, or `Effect.addFinalizer(f)!`                       |
| `Effect.acquireRelease(a, r)`                                                                  | `const x = a! release r(x)!`                                                  |
| `Effect.acquireUseRelease(a, u, r)`, `Effect.scoped(Effect.gen(…))`                            | `scope { const x = a! release r(x)!; u(x)! }`                                 |
| A scoped helper for each iteration of a loop                                                   | `scope { … }` in the loop body; `continue` and `return` work in it            |
| `Effect.provide`, `Effect.exit`, `Effect.forkChild`, `Stream`, `Schedule`, `Effect.all({ … })` | The same                                                                      |
| `Schema.TaggedError` class                                                                     | `error E { … }`                                                               |
| `Schema.Class`                                                                                 | `struct`, for instances; plain objects need `Schema.Struct` (see data)        |
| `Schema.TaggedUnion`, `Data.TaggedEnum`                                                        | `enum`                                                                        |
| `Context.Service` class with `static layer = Layer.effect(…)`                                  | `service S { … }` and `layer SLive: S { … }`                                  |
| `S.use((s) => s.m(x))`, `(yield* S).m(x)`                                                      | `S.m(x)!` for a `service`; `const s = S!` once for a library's service        |
| `Match.value(x).pipe(Match.tag(…))`, `switch (x._tag)`                                         | `match (x) { .A(a) => …, .B => … }`                                           |
| A lookup object with a type guard, an `if` chain over a string                                 | `match (kind) { "csv" => …, "json" => … }`                                    |
| `Option.match(o, { onNone, onSome })`                                                          | `match (o) { .None => …, .Some({ value }) => … }`                             |
| `x._tag === "A"`, `Option.isSome(o)`                                                           | `x is .A`, `o is .Some`                                                       |
| `Object.keys(o) as K[]`                                                                        | `Record.keys(o)` from Effect                                                  |
| `it.effect("…", () => Effect.gen(function* () { … }))`                                         | `it.effect("…", fn () { … })`                                                 |
| `await Effect.runPromise(x)` in a test                                                         | `x!` in `it.effect("…", fn () { … })`                                         |
| Cleanup in `afterEach`                                                                         | `release` in the helper that creates the resource, as below                   |
| `BunRuntime.runMain(Effect.gen(…))`                                                            | `BunRuntime.runMain(fn main() { … }())`                                       |

Blocks and `!` are expressions, so they compose: `throw match (kind) { … }`, `each (…) { … }.join(",")`,
`verbose && Log.info(text)!`. `.pipe(…)` on an `fn` applies to every call, `fn save(…) { … }.pipe(lock.withPermit)`,
instead of a wrapper around each call.

`it.effect` from `@effect/vitest` closes a scope after each test, so a helper that hands its resource to that scope
needs no `afterEach`:

```effect
import { expect, it } from "@effect/vitest"
import { existsSync, mkdtempSync, rmSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"

const temporary = fn () {
  const dir = mkdtempSync(join(tmpdir(), "report-")) release rmSync(dir, { recursive: true })
  return dir
}

it.effect("writes the report", fn () {
  const dir = temporary()!
  writeReport(dir)!
  expect(existsSync(join(dir, "report.md"))).toBe(true)
})
```

## Where the forms differ

- **`catch (e)` is wider than `Effect.catch`.** It also catches an exception thrown by plain code written in the `try`
  block, as an `UnknownError`. `Effect.catch` and `Effect.orElseSucceed` see typed failures only; for them such an
  exception is a defect.
- **After `await`, the `try` marker or a thrown exception, the error is the wrapper**:
  `catch ({ cause }: .UnknownError)` takes the exception out, and `cause: e` would store the wrapper.
- **`Effect.try` and `Effect.tryPromise` turn a `panic` of the code they call into a typed error.** In a `.effect`
  file, call a throwing function with `try f()` and a promise with `await p`, which leave a panic a defect.
- **`defer` runs when its `fn` exits; `release` and `Effect.addFinalizer(f)!` run when the caller's scope closes**,
  and add `Scope` to the function's type.

Either form is fine where the language's is not shorter: `x.pipe(Effect.orElseSucceed(() => d))!` or
`try { x! } catch (e) { d }`, `Option.isNone(o)` or `o is .None`. Combinators that do not handle errors, such as
`Effect.timeout`, `Effect.retry` and `Effect.orDie`, stay in a pipe.

## Migrating Effect TypeScript

Translate one file at a time:

1. Rename it with `git mv src/users.ts src/users.effect` and commit the rename alone, so that git follows the file
   through the rewrite. Imports of it become `from "./users.effect"`.
2. Rewrite it with the table above and the [differences from TypeScript](../SKILL.md#differences-from-typescript),
   until `effect-lang emit src/users.effect > /dev/null` prints no diagnostics.
3. Type-check with `tsc --noEmit --runExternalCode`.
4. Run the tests.

While one file has an `effect1001` to `effect1006` diagnostic, `tsc` reports no type errors in the whole project. When
several people or agents work in it at once, leave no file with such a diagnostic: run step 2 before moving on.

A test whose body is an `async` function stays in a `.ts` file, because the language has no `async`; it imports the
`.effect` modules it tests.
