# Effect Lang specification

Status: **agreed**. Sections marked **Change** describe how the compiler should differ from what it does today; the
[order of work](#order-of-work) says when each of them lands.

This document fixes, for every construct of the language:

- **Syntax**: what the programmer writes.
- **Compiles to**: the TypeScript the compiler generates.
- **Rules**: what the compiler rejects, and with which message.
- **Guarantees**: what `tsc` reports for it, and where.
- **Tests**: which tests pin it now, and which are missing.

[The language reference](language.md) explains the language to its users and [the architecture](architecture.md) explains how
the compiler is built. This document is the contract between the two: a change to a construct changes its section here
and its tests in the same commit.

## Principles

1. **TypeScript unless listed.** Valid TypeScript that this document does not mention compiles to itself, copied with a
   source mapping. The constructs that TypeScript has and the language removes are listed in
   [Removed TypeScript](#removed-typescript).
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

```ts
import * as $Effect from "effect/Effect"   // each Effect module the file uses, as $Name
const $run = …                            // each helper the file uses
<the source, with every construct of this document replaced>
export {}                                  // the file is always a module
```

Imports, exports and declarations that TypeScript has are copied. A `.effect` module imports another one with its
extension, `from "./m.effect"`, and that import is copied as written.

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
| `$panicKey`, `$panic`, `$isPanic`, `$rethrow`, `$unpanic` | a marked exception and the code that passes it on | `panic` in a plain function; `catch (e)`; `await`; `try call()` |
| `$Enum_X`, `$Type_X` | schema constants | `enum`, schema-backed `type` |
| `$Encoded_X` | the encoded type of a recursive declaration | a field type in a cycle |
| `$read`, `$carry` | **Change: removed.** They carried assignments out of blocks; [Blocks](#blocks) forbids those assignments | — |

Temporaries are `$1`, `$2` and so on. The other names the compiler uses are `$e` (the error in a `catch`), `$x` (an
exception), `$s1` (a scope) and `$signal`.

## Removed TypeScript

The following are compile errors, each with a message that names the replacement:

- `===` and `!==`;
- `x!` as a non-null assertion, and `x as T` and `<T>x` as type assertions (`as const` and `satisfies` stay);
- `switch`, `var`, `for (k in o)`, labels, `class`, generators, `async` functions;
- `namespace`, `declare`, decorators and overload signatures;
- a braceless `if` or loop body;
- an expression statement whose only effect is its value, such as `x * 2`.

**Compiles to.** `==` becomes `===` and `!=` becomes `!==`.

**Tests.** Have: D `removed_typescript_syntax`, `type_assertions`, `unused_values`. Add: D for `!==`, generators,
`namespace`, `declare`, decorators, and a braceless loop body.

Newline rules, reserved names and the other lexical rules are syntax only; [the reference](language.md#lexical-rules)
states them. Tests to add: U or D for a line that starts with `(`, `[`, `++`, `--`, `?.`, `instanceof` or `else`; `do {}`
with `while` on the next line; `({ … })` after `=>`; reserved words as property names.

---

## `fn`

**Syntax.**
```ts
fn load(id: string) { … }                    // declaration
const twice = fn (x: number) { … }           // anonymous
fn first<A>(xs: readonly A[]) { … }          // generic
fn retried(n: number) { … }.pipe(Effect.retry({ times: 2 }))
```

**Compiles to.**
```ts
const load = $Effect.fn("load")(function*(id: string) { … })
const twice = $Effect.fnUntraced(function*(x: number) { … })
const first = $Effect.fn("first")(function*<A>(xs: readonly A[]) { … })
const retried = $Effect.fn("retried")(function*(n: number) { … }, ($effect, n) => $effect.pipe(Effect.retry({ times: 2 })))
```

**Rules.** A generic `fn` writes all of its signature or none of it. A named `fn` directly in a `layer` body is a method
of the service.

**Tests.** Have: R `b:add`, `b:anonymous`, `b:firstOf`, `b:pair`, `b:retried`. Add: R for `.pipe` that uses a parameter.

## Signatures

**Syntax.** `fn f(…): A throws E uses R { … }`. Each part is optional and in this order; `never` declares none.

**Compiles to.**

- A full signature becomes the generator's return type:
  ```ts
  function*(id: string): $Effect.fn.Return<string, NotFound, Users> { … }
  ```
- A partial signature becomes checks after the function, and `$ret<A>(…)` at every `return`:
  ```ts
  $Effect.fn("f")(function*(id: string) { return $ret<string>(…) })
    satisfies (...args: never) => $Effect.Effect<string, unknown, unknown>
    satisfies (...args: never) => $Effect.Effect<unknown, NotFound, unknown>
  ```
  The first check is mapped onto the result type, the second onto `throws`, and a third (for `uses`) onto `uses`.

**Rules.** A recursive `fn`, or a cycle of `fn`s, needs a full signature. Without one, `tsc` reports `TS7022` at the
name and `TS7024` at `fn`.

**Guarantees.** A body that fails with, or uses, something the signature does not list is `TS1360` at `throws` or
`uses`. A wrong return value is `TS2345` at the value. A path that ends without `return` is `TS1360` at the result
type.

**Tests.** Have: R `b:typedResult`, `b:logged`, `b:checked`; E `tc:35`, `tc:43`, `tc:46`, `tc:108`, `tc:113`. Add: E for
a mismatch in `uses`; R for a recursive `fn` with a full signature and for mutual recursion; E `TS7022` for a cycle.

## `!`

**Syntax.** `expr!` runs the effect `expr` and gives its result.

**Compiles to.** `yield* $run(expr)`; in an operand position, `(yield* $run(expr))`.

**Rules.**

- `!` outside an `fn` or `layer` body is an error.
- A `!` on the next line, with nothing after it, is an error: `!` stays on the line of its operand.

**Guarantees.** `!` on anything but an effect is `TS2488` at the `!`, with the message
`'!' expects an effect, but got: <type>`.

**Tests.** Have: R throughout; E `tc:24` (a promise), `tc:76` (an `Option`); D `effects_outside_effectful_code`,
`messages_for_newline_mistakes`.

## A call statement without `!`

**Syntax.** In effectful code, a call or `new` used as a statement.

**Compiles to.** `$drop(call) satisfies void`, with the check mapped onto the start of the call.

**Guarantees.** A call that returns an effect is `TS1360` at the call:
`'!' is missing, so this effect never runs`. A call whose type is `any` passes.

**Tests.** Have: E `tc:96`.

## `await`, `await.signal` and the `try` marker

**Syntax.** `await promise`, `await fetch(url, { signal: await.signal })`, `try call()`.

**Compiles to.**
```ts
(yield* $unpanic($Effect.tryPromise(() => promise)))
(yield* $unpanic($Effect.tryPromise(($signal) => fetch(url, { signal: $signal }))))
(yield* $unpanic($Effect.try(() => call())))
```

**Rules.**

- These are allowed only in effectful code.
- Their operand cannot contain `!`, `await` or `try`.

**Guarantees.** They fail with `Cause.UnknownError`, which has the exception in `cause`; a `panic` stays a defect.
`await` on an effect is `TS2769` at `await`.

**Tests.** Have: R `e:fetchValue`, `e:parse`, `e:positiveLater`, `e:positiveMarked`; E `tc:28`; D for an operand that
contains `!`. Add:

- R that the failure is an `UnknownError` with the exception in `cause`;
- R that `await.signal` aborts when the effect is interrupted (the current test does not check this);
- D for an operand that contains `await` or `try`.

## `throw` and `panic`

**Syntax.** `throw new NotFound({ id })`, `panic(value)`, `x ?? panic("…")`.

**Compiles to.**

| | In effectful code | In a plain function |
|---|---|---|
| `throw e` | `return yield* $Effect.fail(e)` | `throw e` |
| `panic(x)` | `(yield* $Effect.die(x))` | `$panic(x)`: throws `x` if it is an `Error`, else an `Error` with `x` as its message and `cause`, marked with `Symbol.for("effect-lang/panic")` |

**Guarantees.**

- `throw` puts the error in the function's type.
- `panic` is a defect everywhere. No `catch` handles it, and `catch (e)` and a plain `catch` rethrow the marked
  exception.
- A `throw` in a plain function is a JavaScript exception, which an enclosing `catch (e)` catches as an
  `UnknownError`.

**Tests.** Have: R `e:lookup`, `e:lookupOrNull("boom")`, `e:positiveOrZero`, `e:positiveOrNull`, `i:unwrap`. Add:

- R that a plain arrow's `throw` is caught by an enclosing `catch (e)`;
- R for a plain `panic` of an `Error` value called from TypeScript.

## `try` and `catch`

**Syntax.**
```ts
try { … }
  catch .NotFound { … }                    // tags without a binding
  catch (e: .Banned) { … }                 // a binding
  catch ({ after }: .Timeout) { … }        // destructured fields
  catch (e: .Offline | .Overloaded) { … }  // several tags, one binding of their union
  catch (e) { … }                          // every other error; must come last
```

**Compiles to.** The `try` block and the `catch` arms become two generators:
```ts
yield* $Effect.gen(function*() { …try block… }).pipe($Effect.catch(($e) => $Effect.gen(function*() {
  if ($Predicate.isTagged($e, "Banned" satisfies $Tag<typeof $e>)) {
    const e = $e;
    …
  } else if (…) {
    …
  } else {
    return yield* $Effect.fail($e)          // a tag no arm handles propagates
  }
})))
```

With `catch (e)`, the `try` generator also catches exceptions thrown by the code written in it:
```ts
$Effect.gen(function*() {
  try { … } catch ($x) {
    $rethrow($x)                            // a panic passes on
    return yield* $Effect.fail(new $Cause.UnknownError($x))
  }
})
```

How the generators complete depends on how the `try` is used; see [Blocks](#blocks).

**Rules.**

- A `try` needs a `catch`, and `finally` is not available in effectful code.
- `catch e` and `catch .A(e)`, the old forms, are errors that show the new form.
- `catch (e: NotFound)` without the dot is an error, as is `catch ({ x })` without tags.
- In a plain function, `try`, `catch (e)` and `finally` are JavaScript's, and `catch (e)` rethrows a panic.

**Guarantees.**

- A tagged `catch` removes its tags from the error type.
- A misspelled tag, or one the block cannot fail with, is `TS1360` at the tag.
- A field that not every tag of a shared binding has is `TS2339` at the field.

**Tests.** Have: R `e:lookup`, `e:failure`, `e:either`, `e:parseOrDefault`, `e:greeting`; E `tc:82`, `tc:125`; D for the
old forms, `catch (e: unknown)` and `catch ({ x })`. Add:

- D for `try` without `catch`, for `catch (e)` that is not last, and for `catch (e: NotFound)`;
- E for a correctly spelled tag the block cannot fail with;
- R that a tagged-only `try` does not catch an exception;
- a type-level check that a handled tag leaves the function's error type.

## Blocks

A **block** is the body of `try`, `catch`, `scope`, `defer`, `release`, `for … par` or `each … par`. Each becomes a
generator function of its own, so that `Effect` can catch its errors, close its scope or run it concurrently.

**Rule (Change).** Inside a block, a variable declared outside the block cannot be assigned. This covers `=`, `+=` and
the other compound operators, `++`, `--`, and a destructuring assignment target.

- The variable is resolved by lexical scope: a variable declared inside the block, at any depth, can be assigned.
- Object properties and array elements can be assigned (`stats.failed += 1`, `xs[i] = 0`).
- A function written inside the block follows TypeScript's rules for callbacks and is not restricted.
- The parameters and the body of an `fn` are not a block, even when the body has a `defer`.

The message, at the assigned name:

```
'failed' is declared outside this catch block and cannot be assigned in it; give the block a value and
assign that (failed += try { … } catch … { … }), or keep the count in a Ref
```

Why: TypeScript does not follow assignments into a nested function, so after such a block it would lose the variable's
narrowed type and could not tell whether the variable was assigned. Values are the alternative:

```ts
const user = try { Users.find(id)! } catch .NotFound { guest }
failed += try { Mail.send(id)!; 0 } catch .Timeout { 1 }
for (let attempt = 1; ; attempt++) {
  try { return Api.fetch(url)! } catch .Timeout { if (attempt == 3) { throw new GaveUp({}) } }
}
```

**Compiles to.** A block completes in one of two ways:

- **Transparent.** No `return`, `break` or `continue` leaves the block, or the block is the function's result or last
  statement. Its generator returns the block's value, or nothing:
  ```ts
  const user = yield* $Effect.gen(function*() { return yield* $run(Users.find(id)) }).pipe(…)
  ```
- **Wrapped.** Otherwise, each completion of the generator is an object `{ $k: "next" | "return" | "break" | "continue",
  $v }`, and the enclosing code dispatches on `$k`:
  ```ts
  const $1 = yield* $Effect.gen(function*() {
    if (id === "root") { return { $k: "return" as const, $v: "admin" } }
    return { $k: "next" as const, $v: yield* $run(Users.find(id)) }
  }).pipe(…)
  if ($1.$k === "return") return $1.$v
  const user = $1.$v
  ```

**Change.** Completions no longer carry assigned variables, and `$read`/`$carry`, `assigned_outer` and the
definite-assignment analysis are removed. The rule above needs a scope-aware check of assignment targets instead.

**Tests.** Have: R `e:early`, `e:tailTry`, `e:firstFound`, `e:greeting`. Add:

- D for each kind of block, for each assignment form, and for a shadowing declaration (allowed);
- D that object properties and functions in a block are allowed.

Remove: the fixtures and type-error cases that assign outer variables in blocks (`e:assignedEverywhere`, `e:lastFound`,
`e:nestedAssign`, `r:assignedInScope`, `r:assignedBesideDefer`, `tc:144`, `tc:154`). Rewrite them with values.

## Blocks used as values

**Syntax.** `try`, `scope`, `match` and `each` give a value where it is used: after `=`, after `return`, as an argument
or operand, or as the last line of another block used as a value. The value is the last line of the arm that ran.
That last line can also be `return`, `throw`, `break`, `continue` or `panic(…)`.

**Compiles to.** A value block inside an expression runs as statements before the statement that holds it, and its
value goes into a temporary:
```ts
console.log(id, match (id) { "a" => 1, _ => 2 })
// becomes
let $5
if ("a" === id) { $5 = 1 } else { $5 = 2 }
$drop(console.log(id, $5)) satisfies void
```

- **Evaluation order is kept.** An operand left of the block that is not a plain name or literal moves into a
  temporary first, and so does a name that the block assigns.
- **Short circuits are kept.** On the right of `&&`, `||` and `??`, in a branch of `? :`, and on the right of `&&=`,
  `||=` and `??=` with a name as target, the statements run only when the operator would evaluate them:
  ```ts
  let $4 = ok
  if ($4) { …; $4 = $3 }
  const a = $4
  ```

**Rules.** A block cannot stand where it would not run before its statement. These are errors:

- a parameter's default value;
- an argument of an optional call `o?.f(…)`;
- an index after `?.`;
- the right of `&&=`, `||=` or `??=` when the target is not a name.

A value block whose last line is an `if`, a loop, a declaration or nothing is an error.

**Tests.** Have: R `b:sumUntilZero`, `b:objectOrder`, `b:keyBeforeValue`, `b:assignsOnlyWhenNeeded`, `e:nestedAssign`;
D `blocks_used_as_values`, `places_that_cannot_hold_blocks`. Add:

- R for a block on the right of `&&`, `||` and `??`, in a branch of `? :`, and on the right of `&&=` and `||=`. The
  test must show that the block does not run when the operator skips it.
- R for a block as an argument after an operand with a side effect, to check the order.
- R for a value block whose last line is `break`, `continue` or `panic(…)`.

## `if` and loops

**Compiles to.** `if`, `for … of`, the counting `for`, `while` and `do … while` are copied, except when the condition
is a value block:
```ts
while (true) { <statements>; if (!(<condition>)) break; <body> }                  // while
while (true) { $3: { <body> } <statements>; if (!(<condition>)) break }           // do … while
```
In the `do … while` form, a `continue` in the body becomes `break $3`, so that the condition still runs. The label is
written only when the body has a `continue`.

**Rules.** `if` and `for` cannot be used as values. A comma expression is allowed only in a counting `for`'s update.

**Tests.** Have: R `b:countdown`, `b:countSkipping`; D `if_and_for_are_statements`. Add: R for `while` with a block
condition; R for `else if`; D for a comma expression outside a `for` update.

## `defer`, `release` and `scope`

**Syntax.**
```ts
defer Log.info("done")!                 // runs when the enclosing block exits
const h = open(path)! release close(h)!  // releases when the enclosing scope closes
scope { … }                              // a scope of its own, which is a block
```

**Compiles to.**
```ts
// defer in an fn body: the body runs in a scope of its own
return yield* $Effect.scopedWith(($s1) => $Effect.gen(function*() {
  yield* $Effect.provideService($Effect.addFinalizer(() =>
    $Effect.asVoid($Effect.orDie($Effect.gen(function*() { … })))), $Scope.Scope, $s1)
  …
}))
// defer in a layer body: a finalizer of the layer
yield* $Effect.addFinalizer(() => $Effect.asVoid($Effect.orDie($Effect.gen(function*() { … }))))
// release
const h = yield* $Effect.acquireRelease(open(path), (h) => $Effect.orDie($Effect.gen(function*() { … })))
// scope
yield* $Effect.scoped($Effect.gen(function*() { … }))
```

**Rules.**

- These are allowed only in effectful code.
- `release` follows a `const`.
- A failure in `defer` or `release` is a defect.

**Decision D2 (Change).** Today `defer` may stand in any block, such as a loop body, and that block silently becomes a
generator. Under [the block rule](#blocks), it would also stop assigning outer variables, with no keyword to show why.
Proposal: `defer` is allowed only directly in an `fn` body, a `layer` body or a `scope` block. Cleanup per loop
iteration is written as:
```ts
for (const path of paths) {
  scope {
    const file = open(path)!
    defer file.close()
    …
  }
}
```

**Tests.** Have: R `r:build`, `r:eachWithCleanup`, `r:readFile`, `r:copyFiles`, `r:scopeOrder`, `r:deferUsesAService`,
`r:open`. Add:

- R that a failing `defer` or `release` becomes a defect;
- R for a `release` body that runs an effect;
- D for `release` after `let` and for `return` in `release`;
- D for `defer` outside an `fn`, `layer` or `scope` (with D2).

## `each`, `for … par`, `each … par` and `par`

**Compiles to.**
```ts
// each (sequential), as a value: a loop in the same generator
const $4 = []
for (const id of ids) { $4.push(…) }
// each … par N
$some(yield* $Effect.forEach(ids, (id) => $Effect.gen(function*() { …; return value }), { concurrency: N }))
// for … par N
yield* $Effect.forEach(ids, (id) => $Effect.gen(function*() { … }), { concurrency: N, discard: true })
// par(a, b)
yield* $run($Effect.all([a, b], { concurrency: "unbounded" }))
```
`continue` in a `par` body returns `$none`, which `$some` drops. `$some` is used only when the body has a `continue`.

**Rules.**

- The list `each` makes must be used.
- A `par` body cannot `break` or `return`.
- `par` needs a limit: a number, an expression in parentheses, or `Infinity`.

**Tests.** Have: R `b:evens`, `b:doubled`, `b:doubledPar`, `r:collectParallel`, `r:reserveAll`, `r:both`; D `loops`. Add:

- R that `par N` with a finite `N` never runs more than `N` bodies at once;
- R that `each … par` keeps input order when bodies finish out of order;
- R that `par()` runs concurrently;
- D for `return` in `for … par`.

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

**Compiles to.** An `if` chain in the same generator. Each test puts the pattern first, so that an impossible pattern
is reported at it. A missing case reaches `$Function.absurd`, mapped onto `match`:
```ts
if ("Card" === p._tag) {
  const { last4 } = p
  …
} else if ("Transfer" === p._tag || "Cash" === p._tag) {
  const p = …
} else {
  throw $Function.absurd(p)
}
```

- A subject that is not a name, or that a pattern rebinds, goes into a temporary.
- As a value, the arms assign a temporary.
- `x is .T` becomes `x._tag === "T"`, or `?._tag` after optional chaining.
- `x is .A | .B` becomes `$is(x, ["A", "B"])`, and `is not` negates either form.

**Rules.**

- A pattern that an earlier arm already matches is an error.
- Only the last of several patterns binds.
- `is` takes no binding.
- `==` next to a short variant is an error.

**Guarantees.**

- A missing case is `TS2345` at `match`.
- A misspelled pattern is `TS2367` at the pattern.
- A misspelled tag after `is … |` is `TS2820` at the tag.
- `is` narrows as `_tag ===` does.

**Tests.** Have: R `d:status`, `d:describe`, `d:kind`, `d:tagOf`, `d:narrow`, `d:cashless`, `d:account`, `d:paysCash`,
`e:required`, `b:firstLong`, `b:sumUntilZero`; E `tc:31`, `tc:89`, `tc:116`; D for duplicates and bindings. Add:

- R for `is` on errors;
- E for a single misspelled `is .X`;
- D for `!=` next to a short variant.

## Variants

**Compiles to.**

- `.Card({ last4 })` becomes `({ _tag: "Card" as const, last4 })`, and `.Cash()` becomes `({ _tag: "Cash" as const })`.
- `Payment.Card(…)` calls the constructor that the `enum` defines.

**Rules.** A bare `.Cash` as a value and `.Cash()` as a pattern are errors.

**Guarantees.** A misspelled short form is `TS2322` at the name where a type is expected.

**Tests.** Have: R `d:full`, `d:make`, `d:cash`; E `tc:93`; D `variants`. Add: R for a short form as an argument and for
`Payment.Card` as a function value.

## Data

**Syntax.** `struct`, `error`, `enum`, schema-backed `type`, `where`, getters.

**Compiles to.**
```ts
class Order extends $Schema.Class<Order>("<key>/Order")({
  id: $Schema.String,
  total: $Schema.Number.check(Schema.isGreaterThanOrEqualTo(0)),
  payment: Payment,
  note: $Schema.optional($Schema.String),
}) {
  static decode = (input: unknown) => $Schema.decodeUnknownEffect($Schema.toCodecJson(Order))(input)
  static encode = (value: Order) => $Schema.encodeEffect($Schema.toCodecJson(Order))(value)
  get label() { … }                                      // getters, copied; a getter's body is plain code
}
class NotFound extends $Schema.TaggedError<NotFound>()("NotFound", { id: $Schema.String }) {
  …decode, encode…
  override get message() { … }
}
const $Enum_Payment = $Schema.TaggedUnion({ Card: { last4: $Schema.String }, Cash: {} })
type Payment = typeof $Enum_Payment.Type
const Payment = globalThis.Object.assign($Enum_Payment, { Card: (fields) => …, Cash: () => …, decode, encode })
const $Type_Reason = $Schema.Literals(["limit", "fraud"]).annotate({ identifier: "Reason" })
type Reason = typeof $Type_Reason.Type
const Reason = globalThis.Object.assign($Type_Reason, { decode, encode })
```

- A reference to a declaration further down becomes `$Schema.suspend(() => X)`.
- A reference inside a cycle also gets the type `$Schema.Codec<X, $Encoded_X>`, with a generated `$Encoded_X`.

**Rules.**

- A field type is one of the schema-backed types; anything else is an error at the type.
- A getter takes no parameters and cannot share a field's name.
- On an `error`, a getter may replace `message` but no other member of every error.
- There are no methods, setters or `static` members.
- An `enum` variant cannot be named like a member of a schema (`Type`, `Encoded`, …).
- A cycle cannot go through a `type` alias.

**Guarantees.**

- A wrong field value in `new` is `TS2322` at the field.
- A `message` getter that does not return a string is `TS2416` at `message`.

**Tests.** Have: R `d:make`, `d:roundTrip`, `d:decodeContact`, `d:Money`, `d:Missing`, recursive declarations; E
`tc:62`, `tc:132`; D `schemas`, `fields`, `getters`. Add:

- R for the JSON form: a `Date` as an ISO string, `bigint` and `URL` as strings, an optional `undefined` as `null`,
  and `decode` accepting `null`;
- R that a failed `decode` is a `SchemaError`;
- R for `where` on an array, and for `boolean`, `unknown` and an error as field types;
- D for a cycle through a `type`, for a lowercase variant name, and for the other reserved variant names.

## Services and layers

**Syntax.**
```ts
service Users { fn find(id: string): User throws NotFound }
layer UsersMemory(seed: User[]): Users { const all = …; fn find(id) { … } }
```

**Compiles to.**
```ts
class Users extends $Context.Service<Users, {
  find(id: string): $Effect.Effect<User, NotFound, never>
}>()("<key>/Users") {
  static find = (id: string) => Users.use(($s) => $s.find(id))
}
const UsersMemory = (seed: User[]) => $Layer.effect(Users, $Effect.gen(function*() {
  const all = …
  const find: Users["Service"]["find"] = $Effect.fn("Users.find")(function*(id) { … })
  return Users.of({ find })
}))
```

**Rules.**

- A layer body cannot `return`.
- A method cannot share a name with a layer parameter or a variable of the body.
- For a service of the same file, a named `fn` that the service does not declare is an error.
- A service method cannot be named `use`.

**Guarantees.**

- A missing method is `TS2741` at the layer's closing brace.
- A wrong method type is `TS2322` at the method.
- An extra method of an imported service is `TS2339` at its `fn`.

**Tests.** Have: R `s`, `g`, `i:GreeterLive`; E `tc:53`, `tc:73`, `tc:105`; D `helpers_in_layers`, `layers_and_enums`.
Add:

- R that a layer without parameters is built once, and that a layer with parameters builds a service per call;
- R for `const log = Log!` in a layer body;
- D for `return` in a layer body;
- E for a layer method that uses a service its signature does not list.

---

## Differences from TypeScript

What `tsc` reports differs from the corresponding TypeScript in these cases, and only these:

1. Messages name the generated types: `Effect<A, E, R>`, generators, `$run`, `$drop`.
2. While any file has a compiler diagnostic (`effect1001` to `effect1006`), `tsc` prints only those diagnostics.
3. A block cannot assign outer variables ([Blocks](#blocks)), where TypeScript's `try` can.
4. Inside an `fn`, an exception thrown by code that is not marked with `try` or `await` is a defect, not a JavaScript
   exception that a caller's `try` would see.

## Decisions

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
- **D4.** Once this document is agreed, the "What the compiler emits" table of the reference becomes a link to it.

## Test plan

### Kinds of tests

| Kind | Where | Pins |
|---|---|---|
| Specification | `tests/spec.rs` | each "Compiles to" block and each example of this document, as described in D3 |
| Diagnostics | `tests/diagnostics.rs` | one `check` per compile error of this document, one `valid` per documented non-error |
| Type errors | `tests/type-errors` | each "Guarantees" entry, with line and column |
| Type check | `tests/fixtures` through `tsc` | that accepted code type-checks |
| Runtime | `tests/*.test.ts` | the behaviour each section describes |
| Formatter | `tests/format.rs` | layout, and that formatting changes no tree and no diagnostic |
| Documentation | `tests/format.rs` | that every example in the reference and the skill compiles with no diagnostic |

### Fixes found by the coverage audit

1. The reference's emit table names `Effect.catchTags`; the compiler uses `Effect.catch` with `Predicate.isTagged`.
2. `examples/library/+check.ts` checks the error type with a condition that is always false.
3. The reference's examples are checked only for an unchanged diagnostic count; they should have none, as the skill's
   do.
4. The fixture `releaseOnTheNextLine` is formatted onto one line, so it no longer tests its name.
5. `e:withTimeout` creates an unrelated `AbortController`, so cancellation is not tested.
6. The reference's list of field types leaves out `null` and `undefined`.

### Order of work

1. Agree on this document.
2. Make the examples of this document tests (D3), and give each "Compiles to" block a concrete example.
3. Make the fixes above.
4. Implement the block rule (D1) and D2, remove `$read`, `$carry` and the assignment analysis, and rewrite the affected
   fixtures.
5. Fill in the "Add" entries of each section.
6. Update the reference and the skill, and point the reference's emit table at this document.
