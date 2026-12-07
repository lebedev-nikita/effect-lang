# Effect Lang specification

Status: **agreed and implemented**. A change to the language starts here.

This document fixes, for every construct of the language:

- **Syntax**: what the programmer writes.
- **Compiles to**: the TypeScript the compiler generates.
- **Rules**: what the compiler rejects, and with which message.
- **Guarantees**: what `tsc` reports for it, and where.
- **Tests**: the tests name the sections they pin, as [Sections](#sections) describes.

[The language reference](language.md) explains the language to its users and [the architecture](architecture.md) explains how
the compiler is built. This document is the contract between the two: a change to a construct changes its section here
and its tests in the same commit.

## Reading the examples

The examples are tests (decision [D3](#decisions)); `crates/effect_lang_compiler/tests/docs.rs` checks them, and
`just grammar-test` parses them with the tree-sitter grammar. The info string of a code block says what it is:

- `ts effect`: an Effect Lang module. It compiles with no diagnostics, unless a `text diagnostics` block follows it.
- `ts effect body`: statements of an `fn` body, compiled inside `fn example() { … }`.
- `ts output`: a fragment of what the example above it compiles to. `…` stands for any text, with the spaces and line
  breaks around it, and a comment after two spaces at the end of a line explains the line and is not compared.
- `text diagnostics`: the diagnostics of the example above it, one per line, as `line:column: effectN: message`.

Other blocks, such as the outlines under **Syntax**, are illustrations. The examples compile as `src/main.effect` of a
package named `app`, so their service keys start with `app/src/main`. The generated code is shown as the compiler
writes it, which is readable but not always well indented.

## Principles

1. **TypeScript unless listed.** Valid TypeScript that this document does not mention compiles to itself, copied with a
   source mapping. The constructs that TypeScript has and the language removes are listed in
   [Removed TypeScript](#removed-typescript), and each of them is rejected rather than given another meaning. The one
   exception is postfix `!`, which runs an effect; `tsc` rejects it on a value that is not an effect.
2. **Effects are explicit.** Only `!` runs an effect, and only the body of an `fn` or a `layer` runs effects. Nothing else
   yields.
3. **A block that runs on its own gives a value.** `try`, `catch`, `scope`, `defer`, `release`, `for … par` and `each … par`
   bodies become separate generator functions. They return a value and do not assign variables declared outside
   them; see [Blocks](#blocks).
4. **Every check has a place.** Each compiler diagnostic, and each `tsc` error caused by a check that the compiler adds,
   is reported at a span of the source, never "in virtual code".
5. **The generated code is small and fixed.** It imports only `effect`, names everything it adds with a `$` prefix, and
   defines only the helpers in [Helpers](#helpers).
6. **Errors as in TypeScript.** For code the compiler accepts, `tsc` reports what it would report for the corresponding
   TypeScript, at the corresponding place, except for [the listed differences](#differences-from-typescript).

## Generated module

A generated module imports each Effect module it uses as `$Name`, defines each helper it uses, then has the source with
every construct of this document replaced, and ends with `export {}`, so that it is always a module. Imports, exports
and declarations that TypeScript has are copied. A `.effect` module imports another one with its extension,
`from "./m.effect"`, and that import is copied as written.

The example at the top of [the language reference](language.md), in full:

```ts effect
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
  return user.role === "admin" ? `hello, admin ${user.name}` : `hello, ${user.name}`
}
```

```ts output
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

class User extends $Schema.Class<User>("app/src/main/User")({ id: $Schema.String, name: $Schema.String, role: $Schema.Literals(["admin", "member"]) }) {
  static decode = (input: unknown) => $Schema.decodeUnknownEffect($Schema.toCodecJson(User))(input)
  static encode = (value: User) => $Schema.encodeEffect($Schema.toCodecJson(User))(value)
}

class Users extends $Context.Service<Users, {
  find(id: string): $Effect.Effect<User, NotFound, never>
}>()("app/src/main/Users") {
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

## Helpers

Helpers are defined in the generated module only when it uses them.

| Helper | Defined as | Used by |
|---|---|---|
| `$run` | `<A>(a: A) => A`, typed so that a non-effect becomes an object `yield*` rejects | `!` |
| `$drop` | `<A>(a: A) => void`, typed so that an effect becomes an object that fails `satisfies void` | a call statement in effectful code |
| `$Tag<E>` | the `_tag` literals of `E` | a tagged `catch` |
| `$ret` | `<A>(a: NoInfer<A>) => A` | a result type in a partial signature |
| `$is` | a type guard over several tags | `is .A \| .B` |
| `$none`, `$some` | a marker and a filter | `continue` in `each … par` |
| `$panicKey`, `$panic`, `$isPanic`, `$rethrow`, `$unpanic` | a marked exception and the code that passes it on | `panic` in a plain function; `catch (e)` and `catch { … }`; `await`; `try call()` |
| `$Enum_X`, `$Type_X` | schema constants | `enum`, schema-backed `type` |
| `$Encoded_X` | the encoded type of a recursive declaration | a field type in a cycle |

Temporaries are `$1`, `$2` and so on. The other names the compiler uses are `$e` (the error in a `catch`), `$x` (an
exception), `$s1` (a scope) and `$signal`.

## Removed TypeScript

The following are compile errors, each with a message that names the replacement:

- `==` and `!=`, TypeScript's loose equality; `===` and `!==` are the equality operators;
- `x!` as a non-null assertion, and `x as T` and `<T>x` as type assertions (`as const` and `satisfies` stay);
- `switch`, `var`, `for (k in o)`, labels, `class`, generators, `async` functions;
- `namespace`, `declare`, decorators and overload signatures;
- a braceless `if` or loop body;
- an expression statement whose only effect is its value, such as `x * 2`.

```ts effect
export const missing = (x: string | null | undefined) => x == null
```

```text diagnostics
1:60: effect1004: '==' is not part of the language; use '==='
```

```ts effect body
if (ready) return
```

```text diagnostics
1:12: effect1004: The body of 'if' needs braces
```

Newline rules, reserved names and the other lexical rules are syntax only; [the reference](language.md#lexical-rules)
states them.

---

## `fn`

**Syntax.**
```ts
fn load(id: string) { … }                    // declaration
const twice = fn (x: number) { … }           // anonymous
fn first<A>(xs: readonly A[]) { … }          // generic
fn retried(n: number) { … }.pipe(Effect.retry({ times: 2 }))
```

**Compiles to.** `Effect.fn` with the name, or `Effect.fnUntraced` without one. Arguments of `.pipe` after the body become
the extra arguments of `Effect.fn`.

```ts effect
fn load(id: string) {
  return Users.find(id)!
}
const twice = fn (x: number) { return x * 2 }
fn first<A>(xs: readonly A[]) { return xs[0] }
fn retried(url: string) {
  return Http.get(url)!
}.pipe(Effect.retry({ times: 2 }))
```

```ts output
const load = $Effect.fn("load")(function*(id: string) { … })
const twice = $Effect.fnUntraced(function*(x: number) { return x * 2 })
const first = $Effect.fn("first")(function*<A>(xs: readonly A[]) { return xs[0] })
const retried = $Effect.fn("retried")(function*(url: string) {
  …
}, ($effect, ...[url]) => $effect.pipe(Effect.retry({ times: 2 })))
```

The function after the body takes the parameters as one rest parameter, so that `Effect.fn` keeps optional
parameters, defaults and rest parameters as they are written.

**Rules.** A generic `fn` writes all of its signature or none of it. A named `fn` directly in a `layer` body is a method
of the service.

The name of an `fn` is the name of its tracing span; a method of a layer runs in a span named `Service.method`. A
named `fn` is an expression too, wherever an expression stands: `export const program = fn main() { … }()` becomes
`export const program = $Effect.fn("main")(function*() { … })()`. A statement that starts with `fn name` is a
declaration, so a call right after its body is an error:

```ts effect
fn main() {
  return Config.load()!
}().pipe(Effect.runFork)
```

```text diagnostics
3:3: effect1001: Expected an expression but found ')'
```

## Signatures

**Syntax.** `fn f(…): A throws E uses R { … }`. Each part is optional and in this order; `never` declares none.

**Compiles to.** A full signature becomes the generator's return type. A partial one becomes checks after the function,
and `$ret<A>(…)` at every `return`; the first check is mapped onto the result type, the second onto `throws`, and a
third (for `uses`) onto `uses`.

```ts effect
fn find(id: string): User throws NotFound uses Users {
  return Users.find(id)!
}
fn name(id: string): string throws NotFound {
  return Users.find(id)!.name
}
```

```ts output
const find = $Effect.fn("find")(function*(id: string): $Effect.fn.Return<User, NotFound, Users> {
```

```ts output
const name = $Effect.fn("name")(function*(id: string) {
  return $ret<string>((yield* $run(Users.find(id))).name)
}) satisfies (...args: never) => $Effect.Effect<string, unknown, unknown> satisfies (...args: never) => $Effect.Effect<unknown, NotFound, unknown>
```

**Guarantees.** A body that fails with, or uses, something the signature does not list is `TS1360` at `throws` or
`uses`. A wrong return value is `TS2345` at the value. A path that ends without `return` is `TS1360` at the result
type. A recursive `fn`, or a cycle of `fn`s, needs a full signature: without one, `tsc` reports `TS7022` at the name
and `TS7024` at `fn`.

## `!`

**Syntax.** `expr!` runs the effect `expr` and gives its result.

**Compiles to.** `yield* $run(expr)`, in parentheses where it is an operand.

```ts effect
fn greet(id: string) {
  const user = Users.find(id)!
  return `hello, ${Users.find(id)!.name}`
}
```

```ts output
  const user = yield* $run(Users.find(id))
  return `hello, ${(yield* $run(Users.find(id))).name}`
```

The `yield*` stays in its operand, so on the right of `&&`, `||` and `??` and in a branch of `? :`, the effect runs
only when the operator evaluates it:

```ts effect body
const name = cached ?? Users.find(id)!.name
verbose && Log.info(name)!
```

```ts output
const name = cached ?? (yield* $run(Users.find(id))).name
verbose && (yield* $run(Log.info(name)))
```

**Rules.**

- `!` outside an `fn` or `layer` body is an error.
- A `!` on the next line, with nothing after it, is an error: `!` stays on the line of its operand.

```ts effect
const user = Users.find("1")!
```

```text diagnostics
1:29: effect1002: '!' is only allowed in fn and layer bodies; it runs an effect, and TypeScript's non-null assertion is not part of the language
```

**Guarantees.** `!` on anything but an effect is `TS2488` at the `!`, with the message
`'!' expects an effect, but got: <type>`.

## A call statement without `!`

**Syntax.** In effectful code, a call or `new` used as a statement.

**Compiles to.** `$drop(call) satisfies void`, with the check mapped onto the start of the call.

```ts effect body
console.log("saving")
Users.save(user)!
```

```ts output
$drop(console.log("saving")) satisfies void
yield* $run(Users.save(user))
```

**Guarantees.** A call that returns an effect is `TS1360` at the call:
`'!' is missing, so this effect never runs`. A call whose type is `any` passes.

## `await`, `await.signal` and the `try` marker

**Syntax.** `await promise`, `await fetch(url, { signal: await.signal })`, `try call()`.

**Compiles to.** `Effect.tryPromise` and `Effect.try`, wrapped in `$unpanic`, which turns a panic back into a defect.

```ts effect body
const res = await fetch(url, { signal: await.signal })
const data = await res.json()
const value = try JSON.parse(data.text)
```

```ts output
const res = (yield* $unpanic($Effect.tryPromise(($signal) => fetch(url, { signal: $signal }))))
const data = (yield* $unpanic($Effect.tryPromise(() => res.json())))
const value = (yield* $unpanic($Effect.try(() => JSON.parse(data.text))))
```

**Rules.**

- These are allowed only in effectful code.
- Their operand cannot contain `!`, `await` or `try`.

**Guarantees.** They fail with `Cause.UnknownError`, which has the exception in `cause`; a `panic` stays a defect.
`await` on an effect is `TS2769` at `await`.

## `throw` and `panic`

**Syntax.** `throw new NotFound({ id })`, `panic(value)`, `x ?? panic("…")`.

**Compiles to.**

| | In effectful code | In a plain function |
|---|---|---|
| `throw e` | `return yield* $Effect.fail(e)` | `throw e` |
| `panic(x)` | `(yield* $Effect.die(x))`; at the end of a block used as a value or of an `fn` body, `return yield* $Effect.die(x)` | `$panic(x)`: throws `x` if it is an extensible `Error`, else a new `Error` with `String(x)` as its message and `x` as its `cause`; either one marked with the property `Symbol.for("effect-lang/panic")`, `true` and not enumerable |

```ts effect
fn find(id: string) {
  if (id === "") { throw new NotFound({ id }) }
  return lookup(id) ?? panic("lookup returned nothing")
}
function positive(n: number) {
  if (n <= 0) { panic(`not positive: ${n}`) }
  return n
}
```

```ts output
  if (id === "") { return yield* $Effect.fail(new NotFound({ id })) }
  return lookup(id) ?? (yield* $Effect.die("lookup returned nothing"))
…
function positive(n: number) {
  if (n <= 0) { $panic(`not positive: ${n}`) }
```

A `panic` that ends a block returns from its generator, so that the block's value keeps its type: here `user` is a
`User`, not `User | undefined`.

```ts effect
fn load(id: string) {
  const user = try { Users.find(id)! } catch (e) { panic(e) }
  return user.name
}
```

```ts output
  }).pipe($Effect.catch(($e) => $Effect.gen(function*() {
    {
      const e = $e;
      return yield* $Effect.die(e)
    }
  }))))
```

**Guarantees.**

- `throw` puts the error in the function's type.
- A `throw` in a plain function is a JavaScript exception, which an enclosing `catch (e)` catches as an
  `UnknownError`.
- `panic` is a defect wherever the language handles exceptions: `catch (e)`, `catch { … }` and a `catch` in a plain
  function rethrow the marked exception, and `try call()` and `await` turn it back into a defect.
- Code outside the language sees an ordinary thrown `Error` and can catch it, and tells a panic by
  `Symbol.for("effect-lang/panic") in e`. So a `.effect` file calls a function that may throw with `try call()` and a
  promise with `await`, not with `Effect.try` and `Effect.tryPromise`:

| Where the exception of a panic arrives | Result |
|---|---|
| `catch (e)`, `catch { … }`, `try call()`, `await`, a `catch` in a plain function of a `.effect` file | a defect |
| `Effect.sync`, `Effect.promise` and other APIs for which an exception is a defect | a defect |
| `Effect.try`, `Effect.tryPromise` | a typed error: an `UnknownError`, or what their `catch` returns |
| `try`/`catch` in TypeScript, `promise.catch` | a caught `Error` |

## `try` and `catch`

**Syntax.**
```ts
try { … }
  catch .NotFound { … }                    // tags without a binding
  catch (e: .Banned) { … }                 // a binding
  catch ({ after }: .Timeout) { … }        // destructured fields
  catch (e: .Offline | .Overloaded) { … }  // several tags, one binding of their union
  catch (e) { … }                          // every other error; must come last
  catch { … }                              // the same without a binding
```

**Compiles to.** The `try` block and the `catch` arms become two generators. The arms test the tag of the error in
order, and a tag no arm handles fails again:

```ts effect
fn profile(id: string) {
  return try {
    Users.find(id)!
  } catch .NotFound {
    guest
  } catch (e: .Banned) {
    banned(e.reason)
  } catch (e: .Offline | .Overloaded) {
    retryLater(e._tag)
  }
}
```

```ts output
  return yield* $Effect.gen(function*() {
    return yield* $run(Users.find(id))
  }).pipe($Effect.catch(($e) => $Effect.gen(function*() {
    if ($Predicate.isTagged($e, "NotFound" satisfies $Tag<typeof $e>)) {
      return guest
    } else if ($Predicate.isTagged($e, "Banned" satisfies $Tag<typeof $e>)) {
      const e = $e;
      return banned(e.reason)
    } else if ($Predicate.isTagged($e, "Offline" satisfies $Tag<typeof $e>) || $Predicate.isTagged($e, "Overloaded" satisfies $Tag<typeof $e>)) {
      const e = $e;
      return retryLater(e._tag)
    } else {
      return yield* $Effect.fail($e)  // a tag no arm handles propagates
    }
  })))
```

With `catch (e)`, the `try` generator also catches exceptions thrown by the code written in it, and the arm handles
every error:

```ts effect
fn parse(text: string) {
  return try {
    JSON.parse(text)
  } catch (e) {
    null
  }
}
```

```ts output
    try {
    …
    } catch ($x) {
      $rethrow($x)  // a panic passes on
      return yield* $Effect.fail(new $Cause.UnknownError($x))
    }
  }).pipe($Effect.catch(($e) => $Effect.gen(function*() {
    {
      const e = $e;
      return null
    }
```

`catch { … }` is `catch (e)` without the binding: it handles every error and exception the same way.

```ts effect
fn parse(text: string) {
  return try { JSON.parse(text) } catch { null }
}
```

```ts output
  }).pipe($Effect.catch(($e) => $Effect.gen(function*() {
    {
      return null
    }
  })))
```

How the generators complete depends on how the `try` is used; see [Blocks](#blocks).

**Rules.**

- A `try` needs a `catch`, and `finally` is not available in effectful code.
- `catch e` and `catch .A(e)`, the old forms, are errors that show the new form.
- `catch (e: NotFound)` without the dot is an error, as is `catch ({ x })` without tags.
- `catch (e)` and `catch { … }` come last.
- In a plain function, `try`, `catch (e)`, `catch { … }` and `finally` are JavaScript's, and the `catch` rethrows a
  panic. Without a binding, it gets one to do that:

```ts effect
const parse = (text: string) => {
  try { return JSON.parse(text) } catch { return null }
}
```

```ts output
  try { return JSON.parse(text) } catch ($x) { $rethrow($x); { return null } }
```

```ts effect body
try { Mail.send(user)! }
```

```text diagnostics
1:1: effect1001: 'try' needs at least one 'catch'
```

```ts effect body
const text = try { await fetchText(url) } catch ({ cause }) { throw new FetchFailed({ cause }) }
```

```text diagnostics
1:50: effect1001: A catch without tags binds a name, as in catch (e); fields are destructured after tags: catch ({ id }: .NotFound), or catch ({ cause }: .UnknownError) for the exception that UnknownError wraps
```

**Guarantees.**

- A tagged `catch` removes its tags from the error type.
- A misspelled tag, or one the block cannot fail with, is `TS1360` at the tag.
- A field that not every tag of a shared binding has is `TS2339` at the field.

## Blocks

A **block** is the body of `try`, `catch`, `scope`, `defer`, `release`, `for … par` or `each … par`. Each becomes a
generator function of its own, so that `Effect` can catch its errors, close its scope or run it concurrently.

**Rule.** Inside a block, a variable declared outside the block cannot be assigned. This covers `=`, `+=` and the
other compound operators, `++`, `--`, and a destructuring assignment target. The error is at the assigned name, and
says what to do for the kind of block:

```ts effect body
let failed = 0
let last = ""
for (const id of ids) {
  try {
    last = Mail.send(id)!
  } catch .Timeout {
    failed += 1
  }
}
for (const id of ids) par 4 { failed++ }
defer { last = "" }
```

```text diagnostics
5:5: effect1002: 'last' is declared outside this try block and cannot be assigned in it; give the try a value and assign that (last = try { … } catch … { … }), or keep last in a Ref
7:5: effect1002: 'failed' is declared outside this catch block and cannot be assigned in it; give the try a value and assign that (failed = try { … } catch … { … }), or keep failed in a Ref
10:31: effect1002: 'failed' is declared outside this for … par body and cannot be assigned in it; the bodies run concurrently, so collect values with each … par, or keep failed in a Ref
11:9: effect1002: 'last' is declared outside this defer block and cannot be assigned in it; it runs when the scope closes, so keep last in a Ref
```

- The variable is resolved by lexical scope: a variable declared inside the block, at any depth, can be assigned.
- Object properties and array elements can be assigned (`stats.failed += 1`, `xs[i] = 0`).
- A function written inside the block follows TypeScript's rules for callbacks and is not restricted.
- A block inside a block is checked on its own: an assignment is reported once, by the innermost block it leaves.
- The parameters and the body of an `fn` are not a block, even when the body has a `defer`.

Why: TypeScript does not follow assignments into a nested function, so after such a block it would lose the variable's
narrowed type and could not tell whether the variable was assigned. Values are the alternative:

```ts effect body
let failed = 0
const user = try { Users.find(id)! } catch .NotFound { guest }
failed += try { Mail.send(id)!; 0 } catch .Timeout { 1 }
const stats = { sent: 0 }
for (const id of ids) par 4 { Mail.send(id)!; stats.sent += 1 }
for (let attempt = 1; ; attempt++) {
  try { return Api.fetch(url)! } catch .Timeout { if (attempt === 3) { throw new GaveUp({}) } }
}
```

**Compiles to.** A block completes in one of two ways.

**Transparent.** No `return`, `break` or `continue` leaves the block, or the block is the function's result or last
statement. Its generator returns the block's value, or nothing:

```ts effect
fn load(id: string) {
  const user = try { Users.find(id)! } catch .NotFound { guest }
  return user.name
}
```

```ts output
  const user = (yield* $Effect.gen(function*() { return yield* $run(Users.find(id)) }).pipe($Effect.catch(($e) => $Effect.gen(function*() {
    …
  }))))
  return user.name
```

**Wrapped.** Otherwise, each completion of the generator is an object `{ $k: "next" | "return" | "break" | "continue",
$v }`, and the enclosing code dispatches on `$k`:

```ts effect
fn load(id: string) {
  const user = try {
    if (id === "root") { return "admin" }
    Users.find(id)!
  } catch .NotFound {
    guest
  }
  return user.name
}
```

```ts output
  const $1 = yield* $Effect.gen(function*() {
    if (id === "root") { return { $k: "return" as const, $v: "admin" } }
    return { $k: "next" as const, $v: yield* $run(Users.find(id)) }
  }).pipe($Effect.catch(($e) => $Effect.gen(function*() {
    if ($Predicate.isTagged($e, "NotFound" satisfies $Tag<typeof $e>)) {
      return { $k: "next" as const, $v: guest }
    } else {
      return yield* $Effect.fail($e)
    }
  })))
  if ($1.$k === "return") return $1.$v
  const user = $1.$v
```

## Blocks used as values

**Syntax.** `try`, `scope`, `match` and `each` give a value where it is used: after `=`, after `return`, as an argument
or operand, or as the last line of another block used as a value. The value is the last line of the arm that ran.
That last line can also be `return`, `throw`, `break`, `continue` or `panic(…)`.

**Compiles to.** A block that is a single generator stays in the expression, as `(yield* …)`. A block that needs
statements, such as a `match`, runs before the statement that holds it, and its value goes into a temporary:

```ts effect body
console.log(id, match (id) { "a" => 1, _ => 2 })
```

```ts output
let $1
if ("a" === id) {
  $1 = 1
} else {
  $1 = 2
}
$drop(console.log(id, $1)) satisfies void
```

- **Evaluation order is kept.** An operand left of the block that is not a plain name or literal moves into a
  temporary first, and so does a name that the block assigns.
- **Short circuits are kept.** On the right of `&&`, `||` and `??`, in a branch of `? :`, and on the right of `&&=`,
  `||=` and `??=` with a name as target, the statements run only when the operator would evaluate them:

```ts effect body
return cached ?? match (n) { 1 => "one", _ => "many" }
```

```ts output
let $2
$2 = cached
if ($2 === undefined || $2 === null) {
  let $1
  …
  $2 = $1
}
return $2
```

**Rules.** A block cannot stand where it would not run before its statement. These are errors:

- a parameter's default value;
- an argument of an optional call `o?.f(…)`;
- an index after `?.`;
- the right of `&&=`, `||=` or `??=` when the target is not a name.

A value block whose last line is an `if`, a loop, a declaration or nothing is an error.

## `if` and loops

**Compiles to.** `if`, `for … of`, the counting `for`, `while` and `do … while` are copied, except when the condition
is a value block that needs statements. Then `while` checks the condition at the top of an endless loop, and
`do … while` at the bottom, where a `continue` of the body becomes a `break` out of a labelled block, so that the
condition still runs. The label is written only when the body has a `continue`.

```ts effect body
while (match (queue.peek()) { "stop" => false, _ => true }) {
  queue.take()
}
do {
  if (queue.skip()) { continue }
  queue.take()
} while (match (queue.peek()) { "stop" => false, _ => true })
```

```ts output
while (true) {
  let $1
  …
  if (!($1)) break
  …
while (true) {
  $5: {
  if (queue.skip()) { break $5 }
  …
  if (!($3)) break
```

**Rules.** `if` and `for` cannot be used as values. A comma expression is allowed only in a counting `for`'s update.

## `defer`, `release` and `scope`

**Syntax.**
```ts
defer Log.info("done")!                 // runs when the enclosing block exits
const h = open(path)! release close(h)!  // releases when the enclosing scope closes
scope { … }                              // a scope of its own, which is a block
```

**Compiles to.** An `fn` body with a `defer` runs in a scope of its own, and the `defer` adds a finalizer to it. A
`release` is `Effect.acquireRelease`, and its body runs when the enclosing scope closes. A `defer` in a `layer` body
adds a finalizer to the layer.

```ts effect
fn copy(from: string, to: string) {
  const input = Files.open(from)! release Files.close(input)!
  defer Log.info("copied")!
  return Files.copy(input, to)!
}
```

```ts output
  return yield* $Effect.scopedWith(($s1) => $Effect.gen(function*() {
  const input = yield* $Effect.acquireRelease(Files.open(from), (input) => $Effect.orDie($Effect.gen(function*() { yield* $run(Files.close(input)) })))
  yield* $Effect.provideService($Effect.addFinalizer(() => $Effect.asVoid($Effect.orDie($Effect.gen(function*() { yield* $run(Log.info("copied")) })))), $Scope.Scope, $s1)
  return yield* $run(Files.copy(input, to))
```

```ts effect body
scope {
  const a = Files.open("a")! release Files.close(a)!
  Files.read(a)!
}
```

```ts output
yield* $Effect.scoped($Effect.gen(function*() {
  const a = yield* $Effect.acquireRelease(Files.open("a"), (a) => $Effect.orDie($Effect.gen(function*() { yield* $run(Files.close(a)) })))
  yield* $run(Files.read(a))
}))
```

**Rules.**

- These are allowed only in effectful code.
- `release` follows a `const`.
- A failure in `defer` or `release` is a defect.

**Rule (decision D2).** `defer` stands directly in an `fn` body, a `layer` body or a `scope` block. Elsewhere it would
turn the block that holds it into a generator, and so into a [block](#blocks) that cannot assign outer variables,
with no keyword to show it:

```ts effect body
for (const path of paths) {
  defer Files.close(path)!
}
```

```text diagnostics
2:3: effect1002: 'defer' is only allowed directly in an fn body, a layer body or a scope block; put the statements it cleans up after in scope { … }
```

A cleanup on every iteration of a loop is a `scope` in the loop body:

```ts effect body
for (const path of paths) {
  scope {
    const file = Files.open(path)!
    defer Files.close(file)!
    Files.read(file)!
  }
}
```

## `each`, `for … par`, `each … par` and `par`

**Compiles to.** A sequential `each` is a loop in the same generator that collects its values. `each … par` and
`for … par` are `Effect.forEach` with the limit as `concurrency`; `continue` in a `par` body returns `$none`, which
`$some` drops, and `$some` is used only when the body has a `continue`. `par(a, b)` is `Effect.all`.

```ts effect
fn names(ids: string[]) {
  const sequential = each (const id of ids) { Users.find(id)!.name }
  const parallel = each (const id of ids) par 8 {
    if (id === "") { continue }
    Users.find(id)!.name
  }
  for (const id of ids) par Infinity { Users.touch(id)! }
  const [a, b] = par(Users.find("a"), Users.find("b"))!
  return [sequential, parallel, a, b]
}
```

```ts output
  const $1 = []
  for (const id of ids) { $1.push((yield* $run(Users.find(id))).name) }
  const sequential = $1
  const parallel = $some(yield* $Effect.forEach(ids, (id) => $Effect.gen(function*() {
    if (id === "") { return $none }
    return (yield* $run(Users.find(id))).name
  }), { concurrency: 8 }))
  yield* $Effect.forEach(ids, (id) => $Effect.gen(function*() { yield* $run(Users.touch(id)) }), { concurrency: Infinity, discard: true })
  const [a, b] = yield* $run($Effect.all([Users.find("a"), Users.find("b")], { concurrency: "unbounded" }))
```

**Rules.**

- The list `each` makes must be used.
- A `par` body cannot `break` or `return`.
- `par` needs a limit: a number, an expression in parentheses, or `Infinity`.

## `match`, patterns and `is`

**Syntax.**
```ts
match (subject) {
  200 | 201 => "ok",                     // literals
  .Card({ last4 }) => last4,             // a variant, destructured
  .Transfer | .Cash(p) => p._tag,        // several variants, one binding of their union
  .None => throw new Missing(),          // throw, return, break or continue as an arm
  _ => "other",
}
x is .Cash          x is not .Card | .Cash
```

**Compiles to.** An `if` chain in the same generator, or in a block of the arrow it stands in. Each test puts the
pattern first, so that an impossible pattern is reported at it. A missing case reaches `$Function.absurd`, mapped onto
`match`. As a value, the arms assign a temporary.

```ts effect
const label = (p: Payment) => match (p) {
  .Card({ last4 }) => `card ${last4}`,
  .Transfer | .Cash(q) => q._tag,
}
const status = (code: number) => match (code) {
  200 | 201 => "ok",
  _ => "other",
}
```

```ts output
const label = (p: Payment) => { let $1; if ("Card" === p._tag) {
  const { last4 } = p
  $1 = `card ${last4}`
} else if ("Transfer" === p._tag || "Cash" === p._tag) {
  const q = p
  $1 = q._tag
} else {
  throw $Function.absurd(p)
}; return $1 }
const status = (code: number) => { let $2; if (200 === code || 201 === code) {
```

- A subject that is not a name, or that a pattern rebinds, goes into a temporary.
- `x is .T` becomes `x._tag === "T"`, or `?._tag` after optional chaining.
- `x is .A | .B` becomes `$is(x, ["A", "B"])`, and `is not` negates either form.

```ts effect
const isCash = (p: Payment) => p is .Cash
const isOther = (p?: Payment) => p?.method is not .Card | .Transfer
```

```ts output
const isCash = (p: Payment) => p._tag === "Cash"
const isOther = (p?: Payment) => !$is(p?.method, ["Card", "Transfer"])
```

**Rules.**

- A pattern that an earlier arm already matches is an error.
- Only the last of several patterns binds.
- `is` takes no binding.
- `===` or `!==` next to a short variant is an error.

**Guarantees.**

- A missing case is `TS2345` at `match`.
- A misspelled pattern is `TS2367` at the pattern.
- A misspelled tag after `is … |` is `TS2820` at the tag.
- `is` narrows as `_tag ===` does.

## Variants

**Compiles to.** The short form is an object literal with its tag; the full form calls the constructor that the `enum`
defines.

```ts effect
const a: Payment = .Card({ last4: "4242" })
const b: Payment = .Cash()
const c = Payment.Card({ last4: "4242" })
```

```ts output
const a: Payment = ({ _tag: "Card" as const, last4: "4242"  })
const b: Payment = ({ _tag: "Cash" as const })
const c = Payment.Card({ last4: "4242" })
```

**Rules.** A bare `.Cash` as a value and `.Cash()` as a pattern are errors.

**Guarantees.** A misspelled short form is `TS2322` at the name where a type is expected.

## Data

**Syntax.** `struct`, `error`, `enum`, schema-backed `type`, `where`, getters.

**Compiles to.** A `struct` is a `Schema.Class`, an `error` a `Schema.TaggedError` and an `enum` a
`Schema.TaggedUnion` with a constructor for each variant. A schema-backed `type` is a schema constant with the type of
the same name. Each gets `decode` and `encode` over the JSON form; a getter is copied into the class.

```ts effect
import { Schema } from "effect"

enum Payment {
  Card { last4: string }
  Cash
}
type Reason = "limit" | "fraud"
struct Order {
  id: string
  total: number where Schema.isGreaterThanOrEqualTo(0)
  payment: Payment
  note?: string
  get label() { return `order ${this.id}` }
}
error Declined {
  reason: Reason
  get message() { return `declined: ${this.reason}` }
}
```

```ts output
const $Enum_Payment = $Schema.TaggedUnion({ Card: { last4: $Schema.String }, Cash: {} })
type Payment = typeof $Enum_Payment.Type
const Payment = globalThis.Object.assign($Enum_Payment, {
  Card: (fields: Parameters<typeof $Enum_Payment.cases.Card.make>[0]) => $Enum_Payment.cases.Card.make(fields),
  Cash: () => $Enum_Payment.cases.Cash.make({}),
  …
})
const $Type_Reason = $Schema.Literals(["limit", "fraud"]).annotate({ identifier: "app/src/main/Reason" })
type Reason = typeof $Type_Reason.Type
```

```ts output
class Order extends $Schema.Class<Order>("app/src/main/Order")({ id: $Schema.String, total: $Schema.Number.check(Schema.isGreaterThanOrEqualTo(0)), payment: Payment, note: $Schema.optional($Schema.String) }) {
  static decode = (input: unknown) => $Schema.decodeUnknownEffect($Schema.toCodecJson(Order))(input)
  static encode = (value: Order) => $Schema.encodeEffect($Schema.toCodecJson(Order))(value)
  get label() { return `order ${this.id}` }
}
class Declined extends $Schema.TaggedError<Declined>()("Declined", { reason: Reason }) {
  …
  override get message() { return `declined: ${this.reason}` }
}
```

- A reference to a declaration further down becomes `$Schema.suspend(() => X)`.
- A reference inside a cycle also gets the type `$Schema.Codec<X, $Encoded_X>`, with a generated `$Encoded_X`.
- The identifier of a `struct` or schema-backed `type` starts with the file's [key](#services-and-layers); an `error`'s
  tag is its name.

**Rules.**

- A field type is one of the schema-backed types; anything else is an error at the type.
- A getter takes no parameters and cannot share a field's name.
- On an `error`, a getter may replace `message` but no other member of every error.
- There are no methods, setters or `static` members.
- An `enum` variant cannot be named like a member of a schema (`Type`, `Encoded`, …).
- A cycle cannot go through a `type` alias.

```ts effect
struct Shape { corners: Map<string, number> }
struct Holder { pos: { x: number, y: number } }
```

```text diagnostics
1:25: effect1005: Generic types are not supported in fields
2:22: effect1005: An object type cannot be a field type; declare a struct for the nested shape and use its name
```

**Guarantees.**

- A wrong field value in `new` is `TS2322` at the field.
- A `message` getter that does not return a string is `TS2416` at `message`.

## Services and layers

**Syntax.**
```ts
service Users { fn find(id: string): User throws NotFound }
layer UsersMemory(seed: User[]): Users { const all = …; fn find(id) { … } }
```

**Compiles to.** A `service` is a `Context.Service` with a static accessor for each method, and a `layer` is
`Layer.effect` over a generator that returns the service's methods. A layer with parameters is a function that
returns the layer.

```ts effect
service Users {
  fn find(id: string): User throws NotFound
}
layer UsersMemory(seed: User[]): Users {
  const all = new Map(seed.map((u) => [u.id, u]))
  fn find(id) {
    const user = all.get(id)
    if (user === undefined) { throw new NotFound({ id }) }
    return user
  }
}
```

```ts output
class Users extends $Context.Service<Users, {
  find(id: string): $Effect.Effect<User, NotFound, never>
}>()("app/src/main/Users") {
  static find = (id: string) => Users.use(($s) => $s.find(id))
}
const UsersMemory = (seed: User[]) => $Layer.effect(Users, $Effect.gen(function*() {
  const all = new Map(seed.map((u) => [u.id, u]))
  const find: Users["Service"]["find"] = $Effect.fn("Users.find")(function*(id) {
    …
  })
  …
  return Users.of({ find })
}))
```

A service's key is the file's key and the service's name. The file's key is the `name` of the nearest `package.json`
above the file, then the file's path from that directory without its extension: `app/src/main` here. Without a
`name`, it is the path alone; without a `package.json`, the file's name. Every tool computes it the same way, so a
file has the same keys in `tsc`, in a bundle and under `effect-lang`.

**Rules.**

- A layer body cannot `return`.
- A method cannot share a name with a layer parameter or a variable of the body.
- A method cannot share a name with an import or a declaration of the module when the layer body refers to that name,
  because there the name is the method. A name the body does not mention is allowed.
- For a service of the same file, a named `fn` that the service does not declare is an error.
- A service method cannot have the name of a member of the generated class: `use`, `useSync`, `of`, `context`, `key`,
  `make`, `name`, `length`, `prototype`, `caller`, `arguments`, `apply`, `call`, `bind`, `toString`, `pipe`, `Service`
  or `Identifier`.

```ts effect
import { lstat } from "node:fs/promises"

layer FileMetaLive: FileMeta {
  fn lstat(path) {
    return await lstat(path)
  }
}
```

```text diagnostics
4:6: effect1002: The method 'lstat' has the name of an import, so 'lstat' in the layer body is the method; rename one of them
```

**Guarantees.**

- A missing method is `TS2741` at the layer's closing brace.
- A wrong method type is `TS2322` at the method.
- An extra method of an imported service is `TS2339` at its `fn`.

---

## Differences from TypeScript

What `tsc` reports differs from the corresponding TypeScript in these cases, and only these:

1. Messages name the generated types: `Effect<A, E, R>`, generators, `$run`, `$drop`.
2. While any file has a compiler diagnostic (`effect1001` to `effect1006`), `tsc` prints only those diagnostics.
3. A block cannot assign outer variables ([Blocks](#blocks)), where TypeScript's `try` can.
4. Inside an `fn`, an exception thrown by code that is not marked with `try` or `await` is a defect, not a JavaScript
   exception that a caller's `try` would see.

## Decisions

These were agreed before the document was written into the compiler.

- **D1. The block rule** as written in [Blocks](#blocks). In particular:
  - functions written inside a block are not restricted;
  - object properties can be assigned;
  - destructuring targets count as assignments.
- **D2. `defer` only directly in an `fn` body, a `layer` body or a `scope` block.**
- **D3. The examples of this document are tests.** There are no snapshots of the compiler's output; what a construct
  compiles to is fixed by its "Compiles to" blocks, and a test keeps them true:
  - each "Compiles to" block is compared with the output for the Effect Lang example above it; `…` matches any text,
    and a `//` comment at the end of a line of the block explains it and is not compared;
  - no command rewrites the blocks, so a change to what a construct compiles to is a change to this document in the
    same commit;
  - every Effect Lang example in this document, the reference and the skill parses without errors both in the
    compiler and in the tree-sitter grammar, and an example of an error gives the message written next to it;
  - every other test names the section it pins, and a check lists the sections that lack a kind of test they need.
- **D4. The reference links here for the generated code.** It no longer has its own table of what the compiler emits.

## Tests

### Kinds of tests

| Kind | Where | Pins |
|---|---|---|
| Documentation | `tests/docs.rs`, `just grammar-test` | the examples of this document, the reference and the skill, as [Reading the examples](#reading-the-examples) describes |
| Diagnostics | `tests/diagnostics.rs` | one `check` per compile error of this document, one `valid` per documented non-error |
| Type errors | `tests/type-errors` | each "Guarantees" entry, with line and column |
| Type check | `tests/fixtures` through `tsc` | that accepted code type-checks |
| Runtime | `tests/*.test.ts` | the behaviour each section describes |
| Formatter | `tests/format.rs` | layout, and that formatting changes no tree and no diagnostic, on the fixtures and the examples |

### Sections

Each test names the sections it pins in a comment, `// spec: try, blocks`: above a `test(…)` in `tests/*.test.ts`
(R, a runtime test), above a `#[test]` in `crates/effect_lang_compiler/tests/diagnostics.rs` (D), or above a case in
`tests/type-errors/cases.effect` (E). `tests/docs.rs` checks that each name is in this table and that each section has
the kinds of tests it needs: a runtime test always, a diagnostics test when it has **Rules**, and a type-error test
when `tsc` reports its **Guarantees**.

| Section | Name | Needs |
|---|---|---|
| [Removed TypeScript](#removed-typescript) | `typescript` | R, D |
| [`fn`](#fn) | `fn` | R, D |
| [Signatures](#signatures) | `signatures` | R, E |
| [`!`](#-) | `run` | R, D, E |
| [A call statement without `!`](#a-call-statement-without-) | `statements` | R, E |
| [`await`, `await.signal` and the `try` marker](#await-awaitsignal-and-the-try-marker) | `await` | R, D, E |
| [`throw` and `panic`](#throw-and-panic) | `throw` | R |
| [`try` and `catch`](#try-and-catch) | `try` | R, D, E |
| [Blocks](#blocks) | `blocks` | R, D |
| [Blocks used as values](#blocks-used-as-values) | `values` | R, D |
| [`if` and loops](#if-and-loops) | `loops` | R, D |
| [`defer`, `release` and `scope`](#defer-release-and-scope) | `resources` | R, D |
| [`each`, `for … par`, `each … par` and `par`](#each-for--par-each--par-and-par) | `par` | R, D |
| [`match`, patterns and `is`](#match-patterns-and-is) | `match` | R, D, E |
| [Variants](#variants) | `variants` | R, D, E |
| [Data](#data) | `data` | R, D, E |
| [Services and layers](#services-and-layers) | `services` | R, D, E |
