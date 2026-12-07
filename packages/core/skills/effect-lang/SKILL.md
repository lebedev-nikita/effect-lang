---
name: effect-lang
description: >
  Use when writing, editing, reviewing or debugging `.effect` files: Effect Lang, a language that compiles to
  TypeScript with Effect 4 (`fn` with postfix `!`, `struct`, `enum`, `error`, `service`, `layer`, tagged `catch`,
  `match`, `each`, `defer`). Also when `tsc` reports an error inside a `.effect` file, or when adding Effect Lang to a
  project.
metadata:
  purpose: >-
    Teaches Effect Lang, so that an agent that has never seen the language can write, check and run .effect code
    from this skill alone.
  type: core
  library: "@effect-lang/core"
  library_version: "0.2.0"
sources:
  - "lebedev-nikita/effect-lang:docs/language.md"
  - "lebedev-nikita/effect-lang:crates/effect_lang_compiler/src/parser.rs"
  - "lebedev-nikita/effect-lang:crates/effect_lang_compiler/src/lower.rs"
  - "lebedev-nikita/effect-lang:tests/fixtures/*.effect"
  - "lebedev-nikita/effect-lang:tests/type-errors/cases.effect"
---

# Effect Lang

Effect Lang is TypeScript with keywords for [Effect](https://effect.website) 4. A `.effect` file keeps TypeScript's
expressions, types, imports and npm packages; the compiler rewrites the keywords into Effect code (generators,
`pipe`, schemas, services), and `tsc` type-checks the result. The compiler knows no types, so the source marks every
place where an effect runs. Write ordinary TypeScript, and reach for a keyword where Effect code would need a
generator, a `pipe` chain or a class.

```effect
import { Effect, Layer } from "effect"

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

export fn greeting(id: string) {
  const user = try { Users.find(id)! } catch .NotFound {
    return "hello, stranger"
  }
  return `hello, ${user.name}`
}

export const run = (id: string) => greeting(id).pipe(Effect.provide(UsersMemory), Effect.runPromise)
```

TypeScript infers `greeting` as `(id: string) => Effect<string, never, Users>`: the handled error is gone and the
service is collected as a dependency.

If you know how to write something in Effect and look for the language's form, or translate Effect TypeScript into
`.effect` files, read [Effect idioms](references/idioms.md).

## Effectful code

`fn` declares a function that returns an `Effect`. The bodies of `fn` and `layer` are **effectful code**: there, postfix
`!` runs an effect and gives its result, and its typed failures propagate to the caller.

| The call returns            | Write          | It fails with             |
| --------------------------- | -------------- | ------------------------- |
| An effect                   | `call()!`      | The effect's typed errors |
| A `Promise`                 | `await call()` | `Cause.UnknownError`      |
| A value, and may throw      | `try call()`   | `Cause.UnknownError`      |
| A value, and does not throw | `call()`       | Nothing                   |

```effect
import { Cause, Effect } from "effect"
import { readFile } from "node:fs/promises"

struct Config { port: number }

error InvalidConfig { path: string, cause: unknown }

service Log {
  fn info(message: string)
}

fn loadConfig(path: string): Config throws InvalidConfig | Cause.UnknownError uses Log {
  const text = await readFile(path, "utf8")
  const json: unknown = try {
    try JSON.parse(text)
  } catch ({ cause }: .UnknownError) {
    throw new InvalidConfig({ path, cause })
  }
  const config = try {
    Config.decode(json)!
  } catch (e: .SchemaError) {
    throw new InvalidConfig({ path, cause: e })
  }
  Log.info(`loaded ${path}`)!
  return config
}

const double = fn (x: number) { return x * 2 }

fn loadName(id: string) {
  const user = Users.find(id)!
  return user.name
}.pipe(Effect.retry({ times: 3 }))
```

- **Only effectful code runs effects.** `!`, `await`, the `try` marker, typed `throw`, tagged `catch`, `defer`,
  `release`, `scope`, `par`, `for … par` and `each … par` work in `fn` and `layer` bodies, and not inside a plain arrow
  function nested in them. A callback that runs effects is an `fn (x) { … }` value; a loop over effects is `for`,
  `each` or `Effect.forEach`.
- **An `fn` call without `!` is a value**: an effect that has not run. `!` goes where the effect is complete:
  `Users.find(id).pipe(Effect.timeout("5 seconds"))!`.
- **`!` stays on the line of its operand**, and comparing a result needs a space: `load()! === x`.
- **`!` keeps short circuits**: on the right of `&&`, `||` and `??`, and in a branch of `? :`, the effect runs only
  when the operator evaluates it, as in TypeScript: `verbose && Log.info(text)!`, `cached ?? load(id)!`.
- **An effect value from a block** is an `fn` called where it stands, `fn () { … }()`. It replaces `Effect.gen` and a
  helper used once: `Layer.effect(Users, fn () { … }())`. A named one works there too:
  `BunRuntime.runMain(fn main() { … }())`, `export const program = fn main() { … }()`. A statement that starts with
  `fn name` is a declaration, so `fn main() { … }().pipe(…)` alone on a line is a syntax error: declare `main`, then
  write `main().pipe(…)`.
- **A named `fn` is traced.** `fn load()` runs in a span named `load`, and a layer method in one named
  `Users.find`; an anonymous `fn ()` has no span. The span's name is the identifier; for any other name, write
  `fn (…) { … }.pipe(Effect.withSpan("load user"))`.
- **`await` and the `try` marker** take the expression that follows, with the precedence of `await`. Their operand
  cannot run effects; bind such a value to a `const` first. Inside the operand of `await`, `await.signal` is the
  cancellation signal: `await fetch(url, { signal: await.signal })`.
- **`throw x`** fails with a typed error that appears in the function's type. Inside a plain arrow function, even one
  in an `fn`, `throw` throws a JavaScript exception, which `catch (e)` catches.
- **`panic(x)`** stops with a defect, which no type shows: `server.address() ?? panic("not listening")`. `catch (e)`,
  the `try` marker, `await` and a `catch` in a plain function pass it on, and so does `Effect.sync`. Code written for
  TypeScript sees an ordinary thrown `Error` and can catch it: `Effect.try` and `Effect.tryPromise` turn it into a
  typed error. So call a throwing function with `try f()` and a promise with `await p`, not with `Effect.try` and
  `Effect.tryPromise`.
- **The signature** is `fn name(params): Result throws Errors uses Services`. Each part is optional, in this order,
  and inferred when omitted; each part written is checked against the body. A declared result type is checked at
  every `return`. `throws never` and `uses never` declare none.
- **A recursive `fn`**, and every cycle of `fn`s that call each other, needs all three parts of the signature:
  `fn depth(t: Tree): number throws never uses never { … }`. Otherwise `tsc` reports `TS7022` at the name.
- **Type parameters** follow the name: `fn first<A>(xs: readonly A[]) { … }`, `fn <A>(x: A) { … }`. A generic `fn`
  writes all three parts of its signature or none.
- **`.pipe(…)` after a function body** applies combinators to the whole function, with the parameters in scope.
- **A program runs at its edge**: `main().pipe(Effect.provide(AppLive), Effect.runPromise)`. From TypeScript, an
  exported `fn` is an ordinary function that returns an `Effect`; `Effect.runPromise` rejects with the typed error
  itself, and `Effect.runPromiseExit` gives the failure as a value.

## Differences from TypeScript

Everything not listed here is TypeScript: expressions, types, `interface`, `type`, destructuring, templates, arrow
functions, `function`, `return`, `if`, loops, `?:`, truthiness, optional semicolons, imports and exports. `export`
works on every declaration: `export fn`, `export struct`, `export layer` and so on.

| TypeScript                                             | Effect Lang                                                                                                                                                                                                                                                      |
| ------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `==`, `!=`                                             | Removed: `===` and `!==` are the equality operators. They compare references; compare data with `Equal.equals`.                                                                                                                                                  |
| `x!` (non-null)                                        | `!` runs an effect. Use `??` or `?.`.                                                                                                                                                                                                                            |
| `x as T`, `<T>x`                                       | A typed declaration `const x: T = …`, `satisfies`, or a schema `decode`. `as const` stays. For typed keys, `Record.keys(o)` and `Record.map(o, f)` from Effect replace `Object.keys(o) as K[]`.                                                                  |
| `async`, generators                                    | `fn` with `!` and `await`.                                                                                                                                                                                                                                       |
| `class`, TS `enum`, `namespace`, `declare`, decorators | `struct`, `enum`, `error`, `service`, `layer`. `struct` and `error` have fields and getters (`get label() { … }`): a class with methods or private fields, and an `async` function, go in a `.ts` module that the `.effect` file imports (`from "./ledger.ts"`). |
| Labels: `outer: for …`, overload signatures            | Removed.                                                                                                                                                                                                                                                         |
| The comma operator                                     | Only in the update of a counting `for`: `i++, j--`.                                                                                                                                                                                                              |
| `switch`                                               | `match`                                                                                                                                                                                                                                                          |
| `var`, `for (k in o)`                                  | `let`/`const`, `for (const k of Object.keys(o))`                                                                                                                                                                                                                 |
| `if (x) y()`                                           | Braces are required on every `if` and loop body.                                                                                                                                                                                                                 |
| `catch (e: NotFound)`                                  | `catch (e: .NotFound)`: after `:` come tags with a dot, not types. `finally` exists only in plain functions; effectful code uses `defer`.                                                                                                                        |
| `import { x } from "./m"`                              | Another `.effect` module is imported with its extension: `from "./m.effect"`.                                                                                                                                                                                    |

These words cannot name a variable, parameter, function or import: `fn`, `error`, `struct`, `enum`, `service`,
`layer`, `match`, `each`, `scope`, `defer`, `release`, `par`, `is`, `not`, `throws`, `uses`, `panic`, and any name
starting with `$`. They work as property names (`text.match(re)`); rename a library export that uses one:
`import { match as matchPattern } from "ts-pattern"`.

## Newlines

A newline ends a statement, except inside `(…)`, `[…]` or an object literal; after a line that ends with an operator,
`=`, `=>`, `,`, `.`, `?` or `:`; and before a line that starts with an operator, `?`, `:`, `?.`, `in`, `instanceof`,
`catch`, `else`, `release`, or a `.` before a lowercase letter.

- **A line that starts with `(`, `[`, `!`, `++`, `--`, or `.` before an uppercase letter starts a new statement**,
  unless the line above ends with an operator, `,` or an opening bracket. It needs no leading `;`.
- **`.Name` with an uppercase letter is an enum variant.** Break a member chain only before lowercase members.
- **A variant after `?` needs a space**: `paid ? .Card(card) : .Cash()`; `?.` is optional chaining.
- **`{` at the start of a statement or after `=>` opens a block.** Wrap an object literal there in parentheses:
  `() => ({ ok: true })`.

## Returns, conditions and values

Functions return with `return`, as in TypeScript; a function that ends without it returns `undefined`. A statement
whose only effect is its value (`x * 2`, a name, a literal) is a compile error: it is usually a missing `return`.

`if` is a statement; a value is `cond ? a : b`. Conditions use JavaScript truthiness.

`try`, `scope`, `each` and `match` give a value where it is used: on the right of `=`, after `return`, as an argument
or operand, or on the last line of another such block. The value is the last line of the block that ran.

```effect
fn pick(id: string) {
  const user = try {
    if (id === "root") { return admin }
    const found = Users.find(id)!
    found.active ? found : guest
  } catch .NotFound {
    guest
  }
  return user.name
}
```

The last line of a block used as a value is an expression, a `return`, `throw`, `break` or `continue`, a `panic(…)`,
or another `try`, `scope`, `match` or `each`. Such a block cannot be a parameter's default value or an argument of an
optional call `o?.f(…)`. An `if`, a loop or a declaration there is a compile error; branch with
`?:` or `match`. Written as statements, these constructs give no value and their blocks are ordinary blocks.

## Errors: `try` and `catch`

```effect
fn lookup(id: string) {
  return try {
    Users.find(id)!
  } catch .NotFound {
    guest
  } catch (e: .Banned) {
    throw new Refused({ reason: e.reason })
  } catch ({ after }: .Timeout) {
    Log.warn(`timed out after ${after}`)!
    cached
  } catch (e) {
    null
  }
}
```

- A tagged `catch .Name` handles the typed error with that tag and removes it from the function's type. It works for
  any tagged error, including a library's: `.SchemaError` from `decode`, `.TimeoutError` from `Effect.timeout`,
  `.NoSuchElementError` from `Effect.fromOption`. The tag must be one the `try` block can fail with; `tsc` reports a
  misspelled or impossible tag at the tag.
- The binding goes in parentheses before the tags: `catch (e: .Banned)`, `catch ({ after }: .Timeout)`. Several tags
  share an arm and one binding: in `catch (e: .NotFound | .Timeout)`, `e` is a `NotFound | Timeout`. Without a
  binding: `catch .NotFound | .Timeout { … }`.
- `catch (e)` comes last and catches every typed error, and also exceptions thrown by code inside the `try` block, as
  `Cause.UnknownError` with the exception in `e.cause`. A `panic` passes through it. Without a use for `e`, write
  `catch { … }`: `try { load()! } catch { 0 }`. Both forms work in a plain function too.
- **After `await`, the `try` marker or a thrown exception, the error is the wrapper `UnknownError`**, and the
  exception is its `cause`. `new MyError({ cause: e })` type-checks and stores the wrapper. Take the exception out
  with the tag, which lets every other error pass:
  `catch ({ cause }: .UnknownError) { throw new MyError({ cause }) }`.
- In effectful code a `try` needs a `catch`. `return` in either block leaves the function.
- The blocks of `try` and `catch`, like those of `scope`, `defer`, `release` and `par`, cannot assign a variable
  declared outside them. Give the `try` a value and assign that, `count += try { send()!; 0 } catch .Timeout { 1 }`;
  a variable declared inside the block, a property (`stats.failed += 1`) and a function inside the block are fine.

## `match`, variants and `is`

```effect
enum Payment {
  Card { last4: string }
  Transfer { iban: string }
  Cash
}

fn describe(p: Payment) {
  const label = match (p) {
    .Card({ last4 }) => `card ${last4}`,
    .Transfer(t) => {
      const bank = Banks.byIban(t.iban)
      `transfer to ${bank.name}`
    },
    .Cash => "cash",
  }
  if (p is .Cash) { return label }
  return `${label}, cashless`
}

const a: Payment = .Card({ last4: "4242" })
const b = Payment.Cash()
```

- A variant value is always a call: `.Cash()`, `Payment.Cash()`. A pattern has no empty call: `.Cash`. A pattern tests
  the tag (`.Card`), binds the value (`.Card(c)`) or destructures it (`.Card({ last4 })`).
- The short form `.Card(…)` is checked against the type expected where it stands: an annotated `const`, a typed
  parameter or result. Where no type is expected, a misspelled tag shows up only later, so write `Payment.Card(…)`.
- `match` arms are separated by commas; patterns are literals, variants and `_`; `.A | .B` shares an arm, and only
  its last pattern binds, for all of them: `.Card | .Transfer(p) => p._tag`. Without `_`, a missing case is a `tsc`
  error at `match`.
- `match (action.type)` over a string or a literal union narrows `action` in each arm, as `if (action.type === "add")`
  would. It replaces a lookup table with a type guard, and an `if` chain.
- An arm body is an expression, a block, or a bare `throw`, `return`, `break` or `continue`:
  `.None => throw new Missing()`. `const`, `let` and other statements need a block.
- `x is .Name`, `x is .A | .B` and `x is not .A | .B` test tags and narrow the type, for enums and errors alike. They
  test the tag alone; bind fields in a `match` arm. After `?.`, `o?.payment is .Cash` is `false` when a link is
  missing. Compare variants with `is`, never `===`.
- Patterns and `is` work on any value with a `_tag`, including Effect's `Option` (`.Some({ value })`, `.None`) and
  `Result` (`.Success({ success })`, `.Failure({ failure })`). Create those with `Option.some(x)`, `Option.none()`,
  `Result.succeed(x)` and `Result.fail(e)`, not with `.Some(…)`: the short form builds a plain object. In effectful code,
  `Effect.fromOption(o)!` and `Effect.fromResult(r)!` unwrap them and fail otherwise, and `Effect.result(e)!` turns a
  failure into a `Result` value.

## Loops and concurrency

```effect
fn reserve(ids: string[]) {
  for (const id of ids) par 8 { Stock.reserve(id)! }
  const names = each (const id of ids) {
    const item = Stock.check(id)!
    if (!item.available) { continue }
    item.name
  }
  const prices = each (const id of ids) par 4 { Prices.get(id)! }
  const [user, orders] = par(Users.find(ids[0]), Orders.recent())!
  return { names, prices, user, orders }
}
```

- `for` loops are statements. `for … of … par N` runs iterations concurrently, at most `N` at a time (`par Infinity`
  for all).
- `each` has the header of `for … of` and makes a list of the last line of each iteration: `continue` skips an
  element, `break` stops. Its list must be used; to loop for effects alone, write `for`. `each` without `par` works in
  plain functions too; `each … par N` keeps the input order.
- The body of `for … par` and `each … par` allows `continue` but not `break` or `return`.
- `par(a, b, …)!` runs a fixed set of effects concurrently and gives a tuple.

## Resources: `defer`, `release`, `scope`

```effect
fn build(dir: string) {
  const tmp = makeTempDir()!
  defer removeDir(tmp)!
  return compile(dir, tmp)!
}

fn openFile(path: string) {
  const handle = await fs.open(path, "w") release await handle.close()
  return handle
}

fn firstLine(path: string) {
  return scope {
    const file = openFile(path)!
    readLine(file)!
  }
}
```

- `defer s` runs the statement or block `s`, with or without effects, when the body that holds it exits, however it
  exits. It stands directly in an `fn`, `layer` or `scope` body; for a cleanup on every iteration of a loop, put
  `scope { … }` in the loop body. In a `layer` body it runs when the layer shuts down.
- `const x = acquire release s` hands the resource to the caller's scope, which runs `s` when it closes, after the
  function's own `defer`s. The clause follows a single `const`, on the same line or at the start of the next, and
  takes a statement or a block. The acquiring part can be a plain expression too:
  `const dir = mkdtempSync(prefix) release rmSync(dir, { recursive: true })`. Directly in a `scope` body, `defer` and
  `release` share the scope and run in reverse order.
- `scope { … }` closes everything acquired inside it when the block exits.
- A failure in `defer` or `release` is a defect, and they cannot `return`.

## Data, services and layers

`struct`, `enum` and `error` declare schema-backed data: `new User({ … })` validates fields, and `User.decode(json)!`
and `User.encode(user)!` convert to and from JSON. A `service` declares methods; a `layer` implements them; calling
`Users.find(id)!` adds `Users` to the caller's dependencies.

- Before declaring data with constraints (`where`), schema-backed `type` aliases, recursive types, JSON conversion,
  or a schema for plain objects, read [data](references/data.md).
- Before writing a `service` or `layer`, using a library's service, providing layers, or calling effects from a
  library callback, read [services and layers](references/services.md).

## Common mistakes

- **An effect without `!` does not run.** `Log.info("x")` as a statement in effectful code is a `tsc` error
  (`'!' is missing, so this effect never runs`); write `Log.info("x")!`. An effect stored or passed without `!` is not
  detected.
- **`!` on a promise, or `await` on an effect**, is a `tsc` error. Match the call to the table in
  [effectful code](#effectful-code).
- **`!` on an `Option` or a `Result`** is a `tsc` error too: they are values, not effects. Write
  `Effect.fromOption(o)!`, which fails with `NoSuchElementError`, or `Effect.fromResult(r)!`; or test them with `match`
  and `is` (`.Some`/`.None`, `.Success`/`.Failure`).
- **A forgotten `return`.** The last expression of a function is not its result; the function returns `undefined`.
- **An effect inside a plain callback.** `items.map((x) => load(x)!)` is a compile error; write
  `each (const x of items) { load(x)! }`.
- **A value block ending with `if`.** End it with `cond ? a : b`, or with a `match`.
- **An outer variable assigned in a `try`, `catch`, `scope`, `defer`, `release` or `par` body** is a compile error.
  Give the block a value and assign it outside (`user = try { … } catch … { … }`); keep a value that a `defer` or
  concurrent bodies change in a `Ref`, or in an object's property.
- **`.Cash` as a value**, or `?.Cash()` without a space. Variants are created with a call, and `?` needs a space before
  a variant.
- **A statement that continues on a line starting with `(` or `[`.** Such a line is a new statement; keep the bracket
  on the line above.
- **TypeScript syntax that is gone**: `==` and `!=`, `x as T`, `catch (e: NotFound)` without the dot, `class`, `switch`,
  braceless `if`. See
  [differences from TypeScript](#differences-from-typescript).
- **A helper in a layer body declared as `fn helper()`** is taken for a service method and rejected. Write
  `const helper = fn (…) { … }`, or `const helper = fn helper(…) { … }` for a span.
- **`cause: e` in `catch (e)` after `await` or `try`** stores the `UnknownError` wrapper, not the exception. Write
  `catch ({ cause }: .UnknownError)`.
- **A call that always fails, used as a statement**, does not narrow types after it: write `return fail(…)!` or
  `throw`.
- **A `struct`, `enum`, `error` or schema-backed `type` named like a JavaScript global** (`SyntaxError`, `Map`) hides
  the global in that file.

## Check the work

1. Compile the files without type-checking, to see the language's own errors quickly, with the `effect-lang` command
   of `@effect-lang/core`, the package that ships this skill:

   ```sh
   npx effect-lang emit src/a.effect src/b.effect > /dev/null
   ```

   It prints the generated TypeScript on stdout, and one diagnostic per line on stderr, and exits with 1 when there
   are any. Codes: `effect1001` syntax, `1002` a construct in the wrong place,
   `1003` a reserved name, `1004` TypeScript syntax that the language removed, `1005` a field type without a schema,
   `1006` a value that is computed and thrown away.

2. Type-check with the project's TypeScript 7.1: `tsc --noEmit --runExternalCode` (or the project's script). Errors
   point at lines of `.effect` files. While any file has a compiler diagnostic (`effect1001` to `effect1006`), `tsc`
   prints only those and no type errors at all, so fix them first. When a message mentions generated code, such as
   `Effect<…>`, a generator or `never`, read [reading tsc errors](references/errors.md).
3. Run the project's tests; Vitest and Vite compile `.effect` imports through `@effect-lang/vite-plugin`. A test in
   TypeScript imports the module (`import { greeting } from "./greet.effect"`) and runs an effect with
   `Effect.runPromise(greeting("1").pipe(Effect.provide(UsersMemory)))`. For code that waits, use `TestClock` from
   `effect/testing` and advance it. A script runs with `effect-lang script.effect`, which compiles in memory and does
   not type-check; `effect-lang --check script.effect` runs `tsc` first.

The work is done when the compiler reports no diagnostics, `tsc` reports no errors in `.effect` files, and the tests
pass. If the project has no `tsconfig.json` with `contentMappers` or no Vite plugin, or runs `.effect` files with Bun,
read [project setup](references/setup.md) first.
