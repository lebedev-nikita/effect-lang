# Effect Lang language reference

Effect Lang is a language that compiles to TypeScript using [Effect](https://effect.website) 4. It keeps TypeScript's
expressions, types and npm interop, and replaces the generator, `pipe` and class boilerplate of Effect code with
keywords.

Source files use the `.effect` extension. The compiler, its tools and the editor support are described in
[architecture](architecture.md). The generated code targets `effect@4.2` and is checked with `typescript@7.1.1-rc`.

```ts
error NotFound { id: string }

struct User {
  id: string
  name: string
  role: "admin" | "member"
}

service Users {
  fn find(id: string): User throws NotFound
}

layer UsersMemory: Users {
  const users = new Map([["1", new User({ id: "1", name: "Ann", role: "admin" })]])

  fn find(id) {
    const user = users.get(id)
    if (user == undefined) { throw new NotFound({ id }) }
    user
  }
}

fn greeting(id: string) {
  const user = try { Users.find(id)! } catch .NotFound {
    return "hello, stranger"
  }
  if (user.role == "admin") { `hello, admin ${user.name}` } else { `hello, ${user.name}` }
}
```

TypeScript infers the type of `greeting` as `(id: string) => Effect<string, never, Users>`: the handled error is gone
and the dependency is collected. [The emitted code](#end-to-end-example) is at the end of this document.

Most examples below are fragments that use names declared elsewhere.

## How it works

The compiler is purely syntactic. It rewrites Effect Lang into TypeScript without knowing any types, and `tsc` checks the
result. Consequences that shape the language:

- Types of results, errors and dependencies are inferred by TypeScript, as in hand-written Effect code.
- Running an effect is always marked in the source (`!`), because the compiler cannot tell an effect from a value.
- A missing `match` arm or a non-boolean condition is reported by `tsc`, not by the Effect Lang compiler.

## Relationship to TypeScript

Expressions, types, imports and exports, destructuring, template literals, `interface`, `type`, arrow functions and
`function` declarations use TypeScript syntax. `export` works on every Effect Lang declaration. The differences:

| TypeScript | Effect Lang |
|---|---|
| `===`, `!==` | `==`, `!=` with the same strict meaning. `===` and `!==` are syntax errors. |
| `cond ? a : b` | `if (cond) { a } else { b }` |
| `switch` | `match` |
| `var` | Removed. `const` and `let` are unchanged. |
| `for (k in obj)` | Removed. Use `Object.keys(obj)`. |
| `x!` (non-null assertion) | Removed. `!` runs an effect. Use `??` or `?.`. |
| `async` functions, generators | Removed. `await` exists only in [effectful code](#effects). |
| `class`, TS `enum`, `namespace`, decorators | Removed. Use `struct`, `enum`, `error`, `service`. |
| Truthiness in conditions | Conditions must be `boolean`. |
| Braceless `if` and loop bodies | Braces are required. |
| `return` required | A function returns its last expression. |
| Semicolons | A newline ends a statement. `;` is allowed only in the header of a counting `for`. |

## Lexical rules

A newline ends a statement, except:

- directly inside `(…)`, `[…]` or an object literal;
- after a line that ends with a binary operator, `=`, `=>`, `,` or `.`;
- before a line that starts with `catch`, `else`, `&&`, `||`, `??`, `?.`, or a `.` that is not followed by an uppercase
  letter;
- inside a type, before a line that starts with `|`, `&`, `?` or `:`;
- between the `}` of a `do` block and its `while`.

```ts
const user = Users.find(id)
  .pipe(Effect.retry({ times: 3 }))!     // continues the previous line
```

A line that starts with `.` followed by an uppercase letter is an [enum variant](#variants), not a continuation.
Variant names must therefore start with an uppercase letter.

Postfix `!` must be on the same line as its operand. `!=` is always the inequality operator, so comparing the result of
a run needs a space: `load()! == x`.

A `{` at the start of a statement, or after `=>`, opens a block. To write an object literal there, wrap it in
parentheses.

`fn`, `error`, `struct`, `enum`, `service`, `layer`, `match`, `scope`, `defer`, `release`, `par`, `is`, `not`,
`throws`, `uses` and `panic` are reserved: they cannot name a variable, parameter, function or import. They remain
valid as property names, so `text.match(re)` and `result.error` work. A library export with one of these names is
renamed where it is imported or destructured:

```ts
import { match as matchPattern } from "ts-pattern"
const { error: failure } = result
```

Every identifier that starts with `$` is also reserved; the compiler uses that prefix for generated code.

## Values and control flow

### Equality

`==` and `!=` compile to `===` and `!==`. They never compare by content: two objects are equal only if they are the same
object. Compare data by content with `Equal.equals(a, b)` from Effect.

### Conditions

The condition of `if`, `while` and `for`, and the operands of `!`, `&&` and `||` inside a condition, must have type
`boolean`.

```ts
if (count > 0) { … }               // not: if (count)
if (name != undefined) { … }       // not: if (name)
if (user?.active == true) { … }    // not: if (user?.active)
```

### Blocks have values

The value of a block is its last expression. A function body is a block, so a function returns its last expression.
`return` always leaves the enclosing function and is only needed for an early exit.

```ts
fn firstAvailable(ids: string[]) {
  for (const id of ids) {
    const item = Stock.check(id)!
    if (item.available) { return item }     // early exit
  }
  throw new OutOfStock({ ids })
}

const double = (x: number) => { x * 2 }     // 4 for double(2); the same rule applies to plain functions
```

`if … else`, `match`, `try … catch` and `scope` are expressions. Each branch is a block, and the value of the construct
is the value of the branch that ran.

- **In a value position** (the right of `=`, an argument, after `return`), every branch must end with an expression, or
  with `throw`, `return` or `panic(…)`. Otherwise it is a compile error.
- **As the last statement of a block or function**, the construct gives its value if every branch ends that way.
  Otherwise it is a plain statement and the block has no value.
- **Anywhere else** its value is discarded.

A function whose last statement has no value (`const`, a loop, `if` without `else`) returns nothing. There is no way to
produce a block's value from the middle of the block; branch with `if … else` at the end.

To return nothing from a function that ends with a call, write `: void` in the signature or `void` before the last
expression. This matters for callbacks passed to libraries that inspect the returned value.

```ts
fn notify(to: string): void { Mail.send(to)! }

fn notifyAgain(to: string) { void Mail.send(to)! }
```

### `if`

Parentheses and braces are required. `else if` chains are written as in TypeScript.

```ts
const label = if (n == 1) { "item" } else { "items" }
```

### Loops

`for … of`, the counting `for`, `while`, `do … while`, `break` and `continue` are written as in TypeScript, with braces
required. Loops have no value, including as the last statement of a function.

```ts
for (const user of users) { … }
for (let i = 0; i < items.length; i++) { … }
while (queue.length > 0) { … }
```

`for … of` has two extensions in [effectful code](#effects).

`par N` between the header and the body runs iterations concurrently, at most `N` at a time. The limit is required;
write `par Infinity` to run everything at once. `continue` ends the current iteration; `break` and `return` are not
allowed in the body.

```ts
for (const id of ids) par 8 { Stock.reserve(id)! }
```

A `for … of` on the right of `=`, as an argument or after `return` collects the value of each iteration, in input order.
These three positions are the only ones. `break`, `continue` and `return` are not allowed in its body.

```ts
const items = for (const id of ids) par 8 { Stock.check(id)! }
```

### `match`

Arms are separated by commas. An arm body is an expression or a block. Patterns are literals, short-form
[variants](#variants) and `_`.

```ts
const text = match (status) {
  200 => "ok",
  404 => "missing",
  _ => "error",
}

const label = match (payment) {
  .Card({ last4 }) => `card ${last4}`,     // destructure the fields
  .Transfer(t) => `transfer to ${t.iban}`, // bind the whole value
  .Cash => "cash",
}
```

Several patterns can share an arm, separated by `|`. Such an arm cannot bind or destructure.

```ts
const kind = match (payment) {
  .Card | .Transfer => "cashless",
  .Cash => "cash",
}
```

Without `_`, a missing case is a `tsc` error that names the unhandled value.

## Effects

`fn` bodies and `layer` bodies are effectful code. `!`, `await`, the `try` marker, typed `throw`, `panic`, tagged
`catch`, `defer`, `release`, `scope`, `par` and collecting `for` are available only there, and not inside a plain
function nested in them.

### `fn` and `!`

`fn` declares a function that returns an effect. Postfix `!` runs an effect and yields its result; failures propagate to
the caller.

```ts
fn loadProfile(id: string) {
  const user = Users.find(id)!
  const orders = Orders.byUser(id)!
  new Profile({ user, orders })
}

const double = fn (x: number) { x * 2 }     // anonymous form
```

Without `!`, a call to an `fn` is a value that can be passed around and run later. The position of `!` shows what runs:

```ts
const user = Users.find(id).pipe(Effect.retry({ times: 3 }), Effect.timeout("5 seconds"))!
```

### Signatures

The result type, `throws` and `uses` are optional, in this order, and inferred when omitted. Each part that is written
is checked against the body.

```ts
fn charge(order: Order): Receipt throws Declined | Timeout uses Bank | Log { … }
fn risky(id: string) throws NotFound { … }       // result and dependencies inferred
fn notify(to: string): void { … }
```

`throws` lists the typed errors. `uses` lists the services the function needs; they are satisfied by providing a
[layer](#services-and-layers). Both take a union.

### `throw` and `panic`

`throw` fails with a typed error that appears in the function's type. `panic(value)` stops with a defect that appears in
no type and is not caught by `catch`.

```ts
if (rows.length == 0) { throw new NotFound({ id }) }
const address = server.address() ?? panic("server is not listening")
```

### `try` and `catch`

`catch` handles typed errors. A `try` block needs at least one `catch`. There is no `finally`; use
[`defer`](#defer-release-and-scope).

```ts
const user = try { Users.find(id)! }
  catch .NotFound { guest }                                       // by tag
  catch .Banned(e) { throw new Refused({ reason: e.reason }) }    // bind the error
  catch .Timeout({ after }) {                                     // destructure its fields
    Log.warn(`timed out after ${after}`)!
    cached
  }
  catch e { null }                                                // everything else
```

- A tagged `catch` removes that error from the function's type. Unhandled errors stay in it.
- Several tags can share an arm, as in `match`: `catch .NotFound | .Timeout { … }`.
- `catch e` must come last and must name its binding. It also catches exceptions thrown by code written inside the
  `try` block. They arrive as `UnknownError`, with the original exception in `e.cause`. Tagged arms never catch
  exceptions.
- `return` inside either block leaves the function.

### `await` and the `try` marker

How a library function is called depends on what it returns.

| The function returns | Call it as | It fails with |
|---|---|---|
| An effect | `call()!` | The effect's typed errors |
| A `Promise` | `await call()` | `UnknownError` |
| A value, and may throw | `try call()` | `UnknownError` |
| A value, and does not throw | `call()` | Nothing |

```ts
fn loadConfig(path: string) {
  const text = await readFile(path, "utf8")
  const json = try JSON.parse(text)
  Config.decode(json)!
}
```

`await` and the `try` marker apply to the expression that follows, with the precedence of `await` in JavaScript. Their
operand cannot contain `!`, `await` or another `try` marker; bind such a value to a `const` first.

An exception from an unmarked call is a defect, unless it happens inside a `try` block with a `catch e` arm.

`!` on a value that is not an effect and `await` on a value that is not a promise are `tsc` errors. The `try` marker on
a call that returns a promise or an effect is not detected at the call; the unexpected value fails where it is used.

Inside the operand of `await`, `await.signal` is the cancellation signal of the running computation. Pass it to APIs
that accept an `AbortSignal`; otherwise a timeout stops waiting but the request keeps running.

```ts
const res = await fetch(url, { signal: await.signal })
```

### `defer`, `release` and `scope`

`defer` runs a statement when the enclosing block exits, however it exits. In a loop body it runs on every iteration;
in a `layer` body it runs when the layer shuts down.

```ts
fn build(dir: string) {
  const tmp = makeTempDir()!
  defer removeDir(tmp)!
  compile(dir, tmp)!
}
```

`release` declares a resource that outlives the function: it is released when the caller's scope closes. The clause
follows a `const` declaration on the same line and takes a statement or a block.

```ts
fn openFile(path: string) {
  const handle = await fs.open(path, "w") release await handle.close()
  handle
}

fn openPool(url: string) {
  const pool = await createPool(url) release {
    Log.info("closing pool")!
    await pool.end()
  }
  pool
}
```

A failure inside `defer` or `release` is a defect, and `return` is not allowed there.

`scope` closes everything acquired inside it when the block exits.

```ts
const text = scope {
  const file = openFile(path)!
  readAll(file)!
}
```

### Concurrency

`par(a, b, …)` is an effect that runs its arguments concurrently and yields a tuple. It takes no limit, because the
number of effects is fixed by the code. For collections, use [`for … par`](#loops). Other combinators come from Effect.

```ts
const [user, orders] = par(Users.find(id), Orders.byUser(id))!
const fiber = worker().pipe(Effect.forkChild)!
```

### `.pipe`

Effect combinators are applied with `.pipe(…)`, as in Effect. A `.pipe(…)` after a function body applies to the whole
function, with the parameters in scope.

```ts
fn loadName(id: string) {
  const user = Users.find(id)!
  user.name
}.pipe(
  Effect.retry({ times: 3 }),
  Effect.annotateLogs({ id }),
)
```

## Data

### `struct`, `enum` and `error`

All three are backed by an Effect schema, so they nest in each other and convert to and from JSON.
Declarations can appear in any order, and can refer to themselves or to each other. Such a cycle must stay inside one
file; a cycle that spans files is rejected by `tsc`.

```ts
enum Payment {
  Card { last4: string }
  Transfer { iban: string }
  Cash
}

struct Order {
  id: string
  total: number
  payment: Payment
  tags: string[]
  note?: string
}

error Declined {
  order: Order
  reason: "limit" | "fraud"
  cause: unknown
}
```

Fields are separated by newlines or commas. A field type can be `string`, `number`, `boolean`, `bigint`, `Date`,
`URL`, a literal, a union, an array, an optional field, `unknown`, or the name of another `struct`, `enum`, `error` or
schema-backed `type`. Functions and other library classes are not allowed as field types; describe such data with an
`interface`.

A `struct` or `error` value is created with `new`. Every `struct`, `enum`, `error` and schema-backed `type` has
`decode(json)` and `encode(value)`, effects that fail with `SchemaError`. They convert between the value and its JSON
form, in which `Date` is an ISO string and `bigint` and `URL` are strings.

```ts
const decoded = Order.decode(json)!
const json = Order.encode(decoded)!
const order = new Order({ id: "o1", total: 10, payment: .Cash(), tags: [] })
throw new Declined({ order, reason: "limit", cause: undefined })
```

### Constraints

`where` after a field type adds checks from Effect's `Schema` module, separated by commas. A value that fails a check is
rejected by `decode` and by `new`.

```ts
import { Schema } from "effect"

struct User {
  name: string where Schema.isMinLength(1), Schema.isMaxLength(100)
  age: number where Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)
}

type Email = string where Schema.isPattern(/^[^@\s]+@[^@\s]+$/)
type Even = number where Schema.makeFilter((n: number) => n % 2 == 0 || "must be even")
```

### `type`

A `type` whose right side is built only from the field types listed above also gets a schema of the same name, so it
can be used as a field type. Any other `type` is a plain TypeScript type.

A name on the right side counts as schema-backed if the file declares it as a `struct`, `enum`, `error` or
schema-backed `type`, or imports it without `type`. Pure types from other modules must therefore be imported with
`import type`.

```ts
type Reason = "limit" | "fraud"
type Shape = Circle | Square

error Refused { reason: Reason, shape: Shape }
```

### Variants

A variant is always created with a call, with or without fields. It has a full form and a short form.

```ts
const a: Payment = Payment.Card({ last4: "4242" })
const b: Payment = .Card({ last4: "4242" })
const c: Payment = Payment.Cash()
const d: Payment = .Cash()
pay(.Cash())
```

The short form is checked against the type expected at that position. Where no type is expected, a misspelled variant
is reported only where the value is later used, so prefer the full form there. Without the call, the full form is the
constructor function, and the short form is a compile error.

Patterns use the short form without an empty call, so the parentheses show which is which: `.Cash()` creates a value,
`.Cash` tests for one. A pattern can test the tag alone (`.Card`), bind the whole value (`.Card(c)`) or destructure its
fields (`.Card({ last4 })`). Patterns appear after `is`, in `match` arms and in `catch`.

`is` and `is not` test the variant, and `tsc` narrows the type afterwards. They work on any tagged value, including
errors.

```ts
if (p is .Cash) { return "cash" }
if (p is not .Card) { return `transfer to ${p.iban}` }
`card ${p.last4}`
```

Writing `==` or `!=` next to a short-form variant is a compile error. Comparing variants in any other way, such as
`p == Payment.Cash()` or `a == b`, compares references like any [equality](#equality) and is not detected.

## Services and layers

A `service` declares an interface; a `layer` implements it. Methods are called through the service name.

```ts
service Users {
  fn find(id: string): User throws NotFound | SqlError
  fn create(input: NewUser): User throws SqlError
}

layer UsersPg: Users {
  const sql = SqlClient.SqlClient!        // a dependency of the layer

  fn find(id) {                           // parameter types come from the service
    const rows = sql`select * from users where id = ${id}`!
    if (rows.length == 0) { throw new NotFound({ id }) }
    User.decode(rows[0])!
  }

  fn create(input) { … }
}

fn rename(id: string, name: string) {
  const user = Users.find(id)!            // adds Users to the function's dependencies
  …
}
```

- **Service methods** have no body, so nothing is inferred: an omitted result type means `void`, an omitted `throws`
  means the method cannot fail, and an omitted `uses` means it needs nothing beyond the layer's own dependencies.
- **A layer body** runs once, when the layer is built. It cannot `return`.
- **Every named `fn`** declared directly in a layer body is a method of the service. Write a helper as
  `const helper = fn (…) { … }`.
- **Method names** that collide with a static member of the generated service class, such as `use`, `of`, `make` and
  `name`, are rejected by the compiler.

A layer can take parameters, for values that do not come from another service, such as test data.

```ts
layer UsersSeeded(seed: User[]): Users {
  const users = new Map(seed.map((user) => [user.id, user]))

  fn find(id) {
    const user = users.get(id)
    if (user == undefined) { throw new NotFound({ id }) }
    user
  }

  fn create(input) { … }
}
```

- **A layer without parameters** is a value. Wherever `UsersPg` is used, it is the same layer, and its service is built
  once.
- **A layer with parameters** is a function. Every call returns a new layer that builds its own service, so call it
  once, keep the result in a `const`, and use that everywhere.

A program is run at its edge by providing layers:

```ts
const AppLive = Layer.mergeAll(UsersPg, OrdersPg)

main().pipe(Effect.provide(AppLive), Effect.runPromise)
```

## Working with libraries

Imports, including `import type`, are written as in TypeScript. Effect itself is imported like any other library.
Libraries built on Effect need only `!`; their services appear in `uses` and are provided by their own layers.

```ts
import { Effect } from "effect"
import { HttpClient } from "effect/http"

fn status(url: string) {
  const client = HttpClient.HttpClient!
  const res = client.get(url).pipe(Effect.timeout("2 seconds"))!
  res.status
}
```

When a library calls your code, an ordinary callback is an arrow function. A callback that needs effects is an `fn`
started through a runtime, one line per entry point:

```ts
const runtime = ManagedRuntime.make(AppLive)
const server = createServer((req, res) => { void runtime.runFork(onRequest(req, res)) })
```

In plain functions, `throw`, `try`, `catch e` and `finally` are JavaScript exceptions as in TypeScript, except that the
`catch` binding is written without parentheses. Callback-style APIs are wrapped with `Effect.callback`.

From TypeScript, an exported `fn` is an ordinary function returning `Effect`, and exported data declarations are
classes and schemas.

## What the compiler emits

| Effect Lang | TypeScript with Effect 4 |
|---|---|
| `fn f(a) { … }` | `const f = Effect.fn("f")(function*(a) { … })` |
| `fn (a) { … }` | `Effect.fnUntraced(function*(a) { … })` |
| `e!` | `yield* e` |
| `await p` | `yield* Effect.tryPromise((signal) => p)` |
| `try call()` | `yield* Effect.try(() => call())` |
| `throw e` | `return yield* Effect.fail(e)` |
| `panic(x)` | `yield* Effect.die(x)` |
| `try { … } catch .A { … } catch e { … }` | A nested `Effect.gen` piped through `Effect.catchTags` and `Effect.catch` |
| `defer s` | `Effect.scopedWith` around the enclosing block and `Scope.addFinalizer` |
| `const x = a release r` | `yield* Effect.acquireRelease(a, (x) => Effect.orDie(r))` |
| `scope { … }` | `yield* Effect.scoped(Effect.gen(…))` |
| `for (const x of xs) par n { … }` | `yield* Effect.forEach(xs, …, { concurrency: n })` |
| `par(a, b)` | `Effect.all([a, b], { concurrency: "unbounded" })` |
| `fn f() { … }.pipe(a, b)` | Extra arguments of `Effect.fn` |
| `: A throws E uses R` | `Effect.fn.Return<A, E, R>`, or a `satisfies` check for a partial signature |
| `decode`, `encode` | `Schema.decodeUnknownEffect` and `Schema.encodeEffect` over `Schema.toCodecJson(T)` |
| `T where a, b` | `T.check(a, b)` on the field's schema |
| `struct` | `Schema.Class` |
| `enum` | `Schema.TaggedUnion` plus constructors |
| `error` | `Schema.TaggedError` |
| A field that refers back to its own declaration | `Schema.suspend(() => T)` with a generated type for the encoded form |
| Schema-backed `type T` | A schema constant `T` and `type T = typeof T.Type` |
| `service` | `Context.Service` plus static accessor methods |
| `layer L: S { … }` | `Layer.effect(S, Effect.gen(…))` |
| `layer L(a: A): S { … }` | A function that returns `Layer.effect(S, Effect.gen(…))` |
| `x is .T` | `x._tag === "T"` |
| `.T({ a })`, `.T()` | `{ _tag: "T", a }`, `{ _tag: "T" }` |
| `E.T()` | A constructor function generated for each variant of `E` |
| `match` | An `if` chain that ends in an `absurd` check |
| `if … else` or `match` as a value | Statements that assign a temporary |
| A condition | The condition, plus never-executed `satisfies boolean` checks for it and for each operand of `!`, `&&`, `\|\|` |

`try`, `catch`, `scope` and a block containing `defer` become a nested generator. A `return` inside them is passed out
through a marker object that the enclosing function checks.

## End-to-end example

`effect-lang emit` prints this for the example at the top of this document:

```ts
import * as $Context from "effect/Context"
import * as $Effect from "effect/Effect"
import * as $Layer from "effect/Layer"
import * as $Predicate from "effect/Predicate"
import * as $Schema from "effect/Schema"

class NotFound extends $Schema.TaggedError<NotFound>()("NotFound", { id: $Schema.String }) {
  static decode = (input: unknown) => $Schema.decodeUnknownEffect($Schema.toCodecJson(NotFound))(input)
  static encode = (value: NotFound) => $Schema.encodeEffect($Schema.toCodecJson(NotFound))(value)
}

class User extends $Schema.Class<User>("User")({ id: $Schema.String, name: $Schema.String, role: $Schema.Literals(["admin", "member"]) }) {
  static decode = (input: unknown) => $Schema.decodeUnknownEffect($Schema.toCodecJson(User))(input)
  static encode = (value: User) => $Schema.encodeEffect($Schema.toCodecJson(User))(value)
}

class Users extends $Context.Service<Users, {
  find(id: string): $Effect.Effect<User, NotFound, never>
}>()("Users") {
  static find = (id: string) => Users.use(($s) => $s.find(id))
}

const UsersMemory = $Layer.effect(Users, $Effect.gen(function*() {
  const users = new Map([["1", new User({ id: "1", name: "Ann", role: "admin" })]])

  const find: Users["Service"]["find"] = $Effect.fn("Users.find")(function*(id) {
    const user = users.get(id)
    if (user === undefined) { return yield* $Effect.fail(new NotFound({ id })) }
    return user
  })

  return Users.of({ find })
}))

const greeting = $Effect.fn("greeting")(function*(id: string) {
  const $1 = yield* $Effect.gen(function*() { return { $v: yield* Users.find(id) } }).pipe($Effect.catch(($e) => $Effect.gen(function*() {
    if ($Predicate.isTagged($e, "NotFound")) {
      return { $r: "hello, stranger" }
    } else {
      return yield* $Effect.fail($e)
    }
  })))
  if ("$r" in $1) return $1.$r
  const user = $1.$v
  if (user.role === "admin") { return `hello, admin ${user.name}` } else { return `hello, ${user.name}` }
})
```
