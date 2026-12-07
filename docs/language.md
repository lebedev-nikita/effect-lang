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
    if (!user) { throw new NotFound({ id }) }
    return user
  }
}

fn greeting(id: string) {
  const user = try { Users.find(id)! } catch .NotFound {
    return "hello, stranger"
  }
  return user.role == "admin" ? `hello, admin ${user.name}` : `hello, ${user.name}`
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
- A missing `match` arm or a wrong result type is reported by `tsc`, not by the Effect Lang compiler.

## Relationship to TypeScript

Expressions, types, imports and exports, destructuring, template literals, `interface`, `type`, arrow functions,
`function` declarations, `return`, `if`, loops, the conditional operator, truthiness and semicolons work as in
TypeScript. `export` works on every Effect Lang declaration. The differences:

| TypeScript | Effect Lang |
|---|---|
| `===`, `!==` | `==`, `!=` with the same strict meaning. `===` and `!==` are syntax errors. |
| `switch` | `match` |
| `var` | Removed. `const` and `let` are unchanged. |
| `for (k in obj)` | Removed. Use `Object.keys(obj)`. |
| `x!` (non-null assertion) | Removed. `!` runs an effect. Use `??` or `?.`. |
| `x as T`, `<T>x` (type assertions) | Removed. Annotate a declaration (`const x: T = …`), check with `satisfies`, or decode the value with a schema. `as const` is kept. |
| `async` functions, generators | Removed. `await` exists only in [effectful code](#effects). |
| `class`, TS `enum`, `namespace`, `declare`, decorators | Removed. Use `struct`, `enum`, `error`, `service`. A class with methods, getters or private fields, and an `async` function, go in a `.ts` module that the `.effect` file imports (`from "./ledger.ts"`). |
| Labelled statements (`outer: for …`) | Removed. |
| Function overload signatures | Removed. Write one signature, or declare overloads in a `.ts` module. |
| Braceless `if` and loop bodies | Braces are required. |
| A statement that has no effect, such as `x * 2` | A compile error, usually a missing `return`. |

## Lexical rules

Semicolons are optional. A newline ends a statement, except:

- directly inside `(…)`, `[…]` or an object literal;
- after a line that ends with a binary operator, `=`, `=>`, `,`, `.`, `?` or `:`;
- before a line that starts with a binary or assignment operator, `?`, `:`, `?.`, `in`, `instanceof`, `catch`, `else`,
  `release`, or a `.` that is not followed by an uppercase letter;
- inside a type, before a line that starts with `|`, `&`, `?` or `:`;
- between the `}` of a `do` block and its `while`.

```ts
const user = Users.find(id)
  .pipe(Effect.retry({ times: 3 }))!     // continues the previous line
const label = user.active
  ? user.name
  : "inactive"
```

A line that starts with `(`, `[`, `!`, `++`, `--` or `.` followed by an uppercase letter starts a new statement, unless
the line above ends with an operator, `,` or an opening bracket. Unlike TypeScript, such a line never continues a
complete statement, so it needs no leading `;`. A `.` followed by an uppercase
letter is an [enum variant](#variants), so variant names must start with an uppercase letter. Names of members of the
schema behind an `enum`, such as `Type`, `Encoded`, `Iso`, `Rebuild` and `DecodingServices`, cannot name a variant.

Postfix `!` must be on the same line as its operand. `!=` is always the inequality operator, so comparing the result of
a run needs a space: `load()! == x`. A variant after `?` needs a space too: `paid ? .Card(card) : .Cash()`, because
`?.` is optional chaining.

A `{` at the start of a statement, or after `=>`, opens a block. To write an object literal there, wrap it in
parentheses.

`fn`, `error`, `struct`, `enum`, `service`, `layer`, `match`, `each`, `scope`, `defer`, `release`, `par`, `is`, `not`,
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

### `return`

Every function returns with `return`, as in TypeScript: `fn`, arrow functions with a block body, `function`
declarations, methods and layer methods. An arrow function with an expression body returns that expression. A function
that ends without `return` returns `undefined`.

```ts
fn firstAvailable(ids: string[]) {
  for (const id of ids) {
    const item = Stock.check(id)!
    if (item.available) { return item }
  }
  throw new OutOfStock({ ids })
}

const double = (x: number) => x * 2
```

An expression statement whose only effect is its value, such as `x * 2`, a name or a literal, is a compile error. It
is usually a missing `return`.

### Blocks used as values

`try`, `scope`, `each` and `match` give a value when it is used: on the right of `=`, after `return`, as an argument or
operand, or on the last line of another block used as a value. The value is the last line of the block that ran.

```ts
const user = try {
  if (id == "root") { return admin }       // leaves the function
  const found = Users.find(id)!
  found.active ? found : guest             // the value of the try
} catch .NotFound {
  guest
}
```

Any statement can appear in such a block. Its last line must be one of:

- an expression, which is the value;
- `return`, `throw`, `break`, `continue`, or an expression that ends in `panic(…)`;
- a `try`, `scope`, `match` or `each`, whose value becomes the block's value.

An `if`, a loop, a declaration or nothing at the end is a compile error. Branch on the value with `cond ? a : b` or
`match`.

Such a block runs where it stands, before the statement that contains it, so it cannot be the default value of a
parameter or an argument of an optional call (`o?.f(…)`). As the right side of `&&`, `||`, `??`, `&&=`, `||=` and
`??=`, it runs only when the operator evaluates it.

The same constructs written as statements give no value, and their blocks are ordinary blocks:

```ts
try {
  Mail.send(user)!
} catch .Timeout {
  Log.warn("mail timed out")!
}
```

A variable assigned inside such a block has the assigned type after it, as after a TypeScript `try`: a
`let user: User | undefined` that every block of a `try` assigns is a `User` afterwards. A `let user: User` that a
`catch` leaves unassigned is reported where it is used, as `Variable 'user' is used before being assigned`.

### `if`

`if` is a statement, as in TypeScript; for a value, write `cond ? a : b`. Parentheses and braces are required, and
`else if` chains are written as in TypeScript. Conditions use JavaScript truthiness.

```ts
if (!user) { throw new NotFound({ id }) }
const label = n == 1 ? "item" : "items"
```

### Loops

`for … of`, the counting `for`, `while`, `do … while`, `break` and `continue` are written as in TypeScript, with braces
required. Loops are statements.

```ts
for (const user of users) { … }
for (let i = 0; i < items.length; i++) { … }
while (queue.length) { … }
```

In [effectful code](#effects), `par N` between the header and the body of `for … of` runs iterations concurrently, at
most `N` at a time. The limit is required; write `par Infinity` to run everything at once. `continue` ends the current
iteration; `break` and `return` are not allowed in the body.

```ts
for (const id of ids) par 8 { Stock.reserve(id)! }
```

### `each`

`each` has the header of `for … of` and makes a list with one element per iteration: the value of the body's last line,
as in [blocks used as values](#blocks-used-as-values). `continue` skips the element; `break` stops and keeps the
elements collected so far.

```ts
const names = each (const id of ids) {
  const user = Users.find(id)!
  if (user.hidden) { continue }
  user.name
}
```

The list must be used; to loop for the effects alone, write `for`. `each` works in plain functions as well.

In effectful code, `par N` runs the iterations concurrently, at most `N` at a time, and the list keeps the input order.
Only `continue` is allowed in its body.

```ts
const items = each (const id of ids) par 8 { Stock.check(id)! }
```

### `match`

Arms are separated by commas. An arm body is an expression, a block, or one of `throw`, `return`, `break` and
`continue`, which leave the `match` without a value. A block follows the rules of
[blocks used as values](#blocks-used-as-values) when the value of the `match` is used. Patterns are literals,
short-form [variants](#variants) and `_`; a pattern that an earlier arm already matches is a compile error.

```ts
const text = match (status) {
  200 => "ok",
  404 => "missing",
  _ => "error",
}

const label = match (payment) {
  .Card({ last4 }) => `card ${last4}`,     // destructure the fields
  .Transfer(t) => {                        // bind the whole value
    const bank = Banks.byIban(t.iban)
    `transfer to ${bank.name}`
  },
  .Cash => "cash",
}

const value = match (cached) {
  .Some({ value }) => value,
  .None => throw new Missing(),            // leaves the function with an error
}
```

Several patterns can share an arm, separated by `|`. Only the last of them binds or destructures, and the binding
covers all of them: its type is the union of the variants.

```ts
const kind = match (payment) {
  .Card | .Transfer(p) => `cashless: ${p._tag}`,
  .Cash => "cash",
}
```

Without `_`, a missing case is a `tsc` error that names the unhandled value.

## Effects

`fn` bodies and `layer` bodies are effectful code. `!`, `await`, the `try` marker, typed `throw`, tagged `catch`,
`defer`, `release`, `scope`, `par`, `for … par` and `each … par` are available only there, and not inside a plain
function nested in them.

### `fn` and `!`

`fn` declares a function that returns an effect. Postfix `!` runs an effect and yields its result; failures propagate to
the caller.

```ts
fn loadProfile(id: string) {
  const user = Users.find(id)!
  const orders = Orders.byUser(id)!
  return new Profile({ user, orders })
}

const double = fn (x: number) { return x * 2 }     // anonymous form
fn first<A>(xs: readonly A[]) { return xs[0] }      // type parameters follow the name; a generic fn
                                                    // writes all of its signature or none of it
const pair = fn <A, B>(a: A, b: B) { return [a, b] as const }
```

Without `!`, a call to an `fn` is a value that can be passed around and run later. The position of `!` shows what runs:

```ts
const user = Users.find(id).pipe(Effect.retry({ times: 3 }), Effect.timeout("5 seconds"))!
```

In effectful code, a call used as a statement that returns an effect is a `tsc` error: the effect would never run.
`!` on a value that is not an effect is a `tsc` error at the `!`.

### Signatures

The result type, `throws` and `uses` are optional, in this order, and inferred when omitted. Each part that is written
is checked against the body. A result type is checked at every `return`, and a body that can end without `return` does
not match it.

```ts
fn charge(order: Order): Receipt throws Declined | Timeout uses Bank | Log { … }
fn risky(id: string) throws NotFound { … }       // result and dependencies inferred
fn notify(to: string): void { … }
```

`throws` lists the typed errors. `uses` lists the services the function needs; they are satisfied by providing a
[layer](#services-and-layers). Both take a union; `throws never` and `uses never` declare none.

A recursive `fn`, and each cycle of `fn`s that call each other, needs a full signature with all three parts. Without
one, TypeScript cannot infer the type and reports `TS7022` at the name.

```ts
fn depth(t: Tree): number throws never uses never {
  return t is .Leaf ? 0 : 1 + Math.max(depth(t.left)!, depth(t.right)!)
}
```

### `throw` and `panic`

`throw` fails with a typed error that appears in the function's type. `panic(value)` stops with a defect that appears in
no type and is not caught by `catch`.

In a plain function, including an arrow function inside an `fn`, `throw` throws a JavaScript exception, which a
`catch (e)` around the code that calls it catches. `panic` stays a defect there too: it throws an exception that
`catch (e)`, a `catch` in a plain function, `try call()` and `await` pass on, so the effect that called the function
dies. Called from TypeScript, such a function throws the value when it is an `Error`, and otherwise an `Error` with
the value as its message and `cause`.

```ts
if (rows.length == 0) { throw new NotFound({ id }) }
const address = server.address() ?? panic("server is not listening")
```

### `try` and `catch`

`catch` handles typed errors. A `try` block needs at least one `catch`. There is no `finally`; use
[`defer`](#defer-release-and-scope). Used as a value, `try` follows the rules of
[blocks used as values](#blocks-used-as-values).

```ts
const user = try { Users.find(id)! }
  catch .NotFound { guest }                                         // by tag
  catch (e: .Banned) { throw new Refused({ reason: e.reason }) }    // bind the error
  catch ({ after }: .Timeout) {                                     // destructure its fields
    Log.warn(`timed out after ${after}`)!
    cached
  }
  catch (e: .Offline | .Overloaded) { fallback(e._tag) }           // several tags, one binding
  catch (e) { null }                                                // everything else
```

- A tagged `catch` removes that error from the function's type. Unhandled errors stay in it.
- A tag must be one that the `try` block can fail with; `tsc` reports a misspelled or impossible tag at the tag.
- The binding goes in parentheses before the tags. With several tags it covers all of them: in
  `catch (e: .Offline | .Overloaded)`, `e` is an `Offline | Overloaded`. Without a binding, the tags follow `catch`
  directly: `catch .Offline | .Overloaded { … }`.
- The tags after `:` are tags, not types: `catch (e: NotFound)` without the dot is an error.
- `catch (e)` must come last and must name its binding. It also catches exceptions thrown by code written inside the
  `try` block, except a [`panic`](#throw-and-panic). They arrive as `UnknownError`, with the original exception in
  `e.cause`. Tagged arms never catch exceptions.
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
  return Config.decode(json)!
}
```

`await` and the `try` marker apply to the expression that follows, with the precedence of `await` in JavaScript. Their
operand cannot contain `!`, `await` or another `try` marker; bind such a value to a `const` first.

An exception from an unmarked call is a defect, unless it happens inside a `try` block with a `catch (e)` arm.

`!` on a value that is not an effect and `await` on a value that is not a promise are `tsc` errors. `Option` and `Result`
values from Effect are not effects: turn them into one with `Effect.fromOption(o)!` and `Effect.fromResult(r)!`, which
fail with `NoSuchElementError` and with the `Result`'s error. The `try` marker on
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
follows a `const` declaration, on the same line or at the start of the next one, and takes a statement or a block.

```ts
fn openFile(path: string) {
  const handle = await fs.open(path, "w") release await handle.close()
  return handle
}

fn openPool(url: string) {
  const pool = await createPool(url) release {
    Log.info("closing pool")!
    await pool.end()
  }
  return pool
}
```

A failure inside `defer` or `release` is a defect, and `return` is not allowed there. Directly in a `scope` body, `defer`
and `release` share the scope, so they run in reverse order of the statements that registered them.

`scope` closes everything acquired inside it when the block exits. Used as a value, its block follows the rules of
[blocks used as values](#blocks-used-as-values).

```ts
const text = scope {
  const file = openFile(path)!
  readAll(file)!
}
```

### Concurrency

`par(a, b, …)` is an effect that runs its arguments concurrently and yields a tuple. It takes no limit, because the
number of effects is fixed by the code. For collections, use [`for … par`](#loops) or [`each … par`](#each). Other
combinators come from Effect.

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
  return user.name
}.pipe(
  Effect.retry({ times: 3 }),
  Effect.annotateLogs({ id }),
)
```

## Data

### `struct`, `enum` and `error`

All three are backed by an Effect schema, so they nest in each other and convert to and from JSON.
Declarations can appear in any order, and can refer to themselves or to each other. Such a cycle must stay inside one
file, because `tsc` rejects a cycle that spans files, and it must go through a `struct`, `enum` or `error`: a `type`
alias cannot be part of it.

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
form, in which `Date` is an ISO string, `bigint` and `URL` are strings, and an optional field that holds `undefined` is
`null`; `decode` accepts a missing key or `null` for it.

```ts
const decoded = Order.decode(json)!
const json = Order.encode(decoded)!
const order = new Order({ id: "o1", total: 10, payment: .Cash(), tags: [] })
throw new Declined({ order, reason: "limit", cause: undefined })
```

A `struct` or `error` can have getters, which compute a value from the fields with `this`. A getter is plain code,
takes no parameters and is not part of the schema: `new` and the JSON form have only the fields. A `message` getter
replaces the message of an error, which logs and `Cause` show. Methods, setters and `static` members are not part of
the language; write a function that takes the value. A getter cannot share its name with a field, and on an `error`
it cannot replace `name`, `stack`, `cause` or another member that every error has. Variants of an `enum` have only
fields.

```ts
struct Money {
  amount: number
  currency: "EUR" | "USD"

  get label(): string {
    return `${this.amount.toFixed(2)} ${this.currency}`
  }
}

error NotFound {
  id: string

  get message() {
    return `user ${this.id} not found`
  }
}
```

### Constraints

`where` after a field type adds checks from Effect's `Schema` module, separated by commas. A value that fails a check is
rejected by `decode` and by `new`. The checks apply to the whole field type: `tags: string[] where
Schema.isMinLength(1)` requires a non-empty array.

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
`import type`. A union of errors for a `throws` clause that includes a library error, such as `Cause.TimeoutError`, is
written in the signature itself, or its library type is imported with `import type`.

A schema-backed `type`, like a `struct`, `enum` or `error`, is also a value, so a name such as `SyntaxError` or `Map`
hides the JavaScript global in that file.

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
fields (`.Card({ last4 })`) in a `match` arm. After `is` and in `catch` a tag stands alone; `catch` binds the error
in parentheses, as in `catch (e: .Declined)`.

`is` and `is not` test a variant, or several separated by `|`, and `tsc` narrows the type afterwards. They work on
any tagged value, including errors. After optional chaining, `order?.payment is .Cash` is `false` when `order` or
`payment` is missing.

```ts
if (p is .Cash) { return "cash" }
if (p is not .Card) { return `transfer to ${p.iban}` }
return `card ${p.last4}`

const cashless = (p: Payment) => p is .Card | .Transfer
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
    return User.decode(rows[0])!
  }

  fn create(input) { … }
}

fn rename(id: string, name: string) {
  const user = Users.find(id)!            // adds Users to the function's dependencies
  …
}
```

- **Service methods** have no body, so nothing is inferred: an omitted result type means `void`, an omitted `throws`
  means the method cannot fail, and an omitted `uses` means the method needs no service when it runs. A method reaches
  another service through a value that the layer body gets once, `const log = Log!`, and calls `log.info(…)!`; that
  service becomes a dependency of the layer.
- **A layer body** runs once, when the layer is built. It cannot `return`.
- **Every named `fn`** declared directly in a layer body is a method of the service. Write a helper as
  `const helper = fn (…) { … }`; a named `fn` that the service does not declare is an error. A method cannot have the name of a parameter of the layer or a variable of its body.
- **Method names** that collide with a static member of the generated service class, such as `use`, `of`, `make` and
  `name`, are rejected by the compiler.

A layer can take parameters, for values that do not come from another service, such as test data.

```ts
layer UsersSeeded(seed: User[]): Users {
  const users = new Map(seed.map((user) => [user.id, user]))

  fn find(id) {
    const user = users.get(id)
    if (!user) { throw new NotFound({ id }) }
    return user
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
  return res.status
}
```

When a library calls your code, an ordinary callback is an arrow function. A callback that needs effects is an `fn`
started through a runtime, one line per entry point:

```ts
const runtime = ManagedRuntime.make(AppLive)
const server = createServer((req, res) => { runtime.runFork(onRequest(req, res)) })
```

In plain functions, `throw`, `try`, `catch (e)` and `finally` are JavaScript exceptions as in TypeScript.
Callback-style APIs are wrapped with `Effect.callback`. The comma
operator exists only in the update clause of a counting `for`: `for (let i = 0, j = n; i < j; i++, j--)`.

From TypeScript, an exported `fn` is an ordinary function returning `Effect`, and exported data declarations are
classes and schemas.

## What the compiler emits

| Effect Lang | TypeScript with Effect 4 |
|---|---|
| `fn f(a) { … }` | `const f = Effect.fn("f")(function*(a) { … })` |
| `fn (a) { … }` | `Effect.fnUntraced(function*(a) { … })` |
| `e!` | `yield* $run(e)`, where `$run` returns its argument and only checks its type |
| `await p` | `yield* Effect.tryPromise((signal) => p)` |
| `try call()` | `yield* Effect.try(() => call())` |
| `throw e` | `return yield* Effect.fail(e)` |
| `panic(x)` | `yield* Effect.die(x)`; in a plain function, `$panic(x)`, which throws a marked exception |
| `try { … } catch .A { … } catch (e) { … }` | A nested `Effect.gen` piped through `Effect.catchTags` and `Effect.catch` |
| `defer s` | `Effect.scopedWith` around the enclosing block and `Scope.addFinalizer` |
| `const x = a release r` | `yield* Effect.acquireRelease(a, (x) => Effect.orDie(r))` |
| `scope { … }` | `yield* Effect.scoped(Effect.gen(…))` |
| `for (const x of xs) par n { … }` | `yield* Effect.forEach(xs, …, { concurrency: n, discard: true })` |
| `each (const x of xs) { … }` | A temporary array and a `for … of` that pushes each value |
| `each (const x of xs) par n { … }` | `yield* Effect.forEach(xs, …, { concurrency: n })` |
| `par(a, b)` | `Effect.all([a, b], { concurrency: "unbounded" })` |
| `fn f() { … }.pipe(a, b)` | Extra arguments of `Effect.fn` |
| `: A throws E uses R` | `Effect.fn.Return<A, E, R>`, or a `satisfies` check for a partial signature |
| `decode`, `encode` | `Schema.decodeUnknownEffect` and `Schema.encodeEffect` over `Schema.toCodecJson(T)` |
| `T where a, b` | `T.check(a, b)` on the field's schema |
| `struct` | `Schema.Class` |
| `enum` | `Schema.TaggedUnion` plus constructors |
| `error` | `Schema.TaggedError` |
| A getter in a `struct` or `error` | The same getter in the class; `override get message()` for an error |
| A field that refers back to its own declaration | `Schema.suspend(() => T)` with a generated type for the encoded form |
| Schema-backed `type T` | A schema constant `T` and `type T = typeof T.Type` |
| `service` | `Context.Service` plus static accessor methods |
| `layer L: S { … }` | `Layer.effect(S, Effect.gen(…))` |
| `layer L(a: A): S { … }` | A function that returns `Layer.effect(S, Effect.gen(…))` |
| `x is .T` | `x._tag === "T"` |
| `x is .A \| .B` | `$is(x, ["A", "B"])`, a type guard defined in the file |
| `.T({ a })`, `.T()` | `{ _tag: "T", a }`, `{ _tag: "T" }` |
| `E.T()` | A constructor function generated for each variant of `E` |
| `match` | An `if` chain that ends in an `absurd` check |
| `match` as a value, or `cond ? a : b` whose branch needs statements | Statements that assign a temporary |

`try`, `catch`, `scope` and a block containing `defer` become a nested generator. A `return`, `break` or `continue`
inside them is passed out through an object that tells how the block ended, which the enclosing function checks,
unless the construct is the function's result or its last statement. The same object carries the outer variables that
the block assigns, so that `tsc` knows their types after it.

## End-to-end example

`effect-lang emit` prints this for the example at the top of this document:

```ts
import * as $Context from "effect/Context"
import * as $Effect from "effect/Effect"
import * as $Layer from "effect/Layer"
import * as $Predicate from "effect/Predicate"
import * as $Schema from "effect/Schema"
const $run = <A,>(a: A): [A] extends [$Effect.Effect<any, any, any>] ? A : { "'!' expects an effect, but got": A } => a as never
type $Tag<E> = E extends { readonly _tag: infer K extends string } ? K : never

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
    if (!user) { return yield* $Effect.fail(new NotFound({ id })) }
    return user
  })

  return Users.of({ find })
}))

const greeting = $Effect.fn("greeting")(function*(id: string) {
  const $1 = yield* $Effect.gen(function*() { return { $k: "next" as const, $v: yield* $run(Users.find(id)) } }).pipe($Effect.catch(($e) => $Effect.gen(function*() {
    if ($Predicate.isTagged($e, "NotFound" satisfies $Tag<typeof $e>)) {
      return { $k: "return" as const, $v: "hello, stranger" }
    } else {
      return yield* $Effect.fail($e)
    }
  })))
  if ($1.$k === "return") return $1.$v
  const user = $1.$v
  return user.role === "admin" ? `hello, admin ${user.name}` : `hello, ${user.name}`
})

export {}
```
