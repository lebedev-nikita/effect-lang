# Data: `struct`, `enum`, `error` and `type`

All three declarations are backed by an Effect schema, so they nest in each other and convert to and from JSON.
Declarations can appear in any order and refer to themselves or each other. Such a cycle must stay inside one file,
because `tsc` rejects a cycle across files, and must go through a `struct`, `enum` or `error`: a `type` alias cannot
be part of it.

```effect
import { Schema } from "effect"

enum Payment {
  Card { last4: string }
  Transfer { iban: string }
  Cash
}

struct Order {
  id: string
  total: number where Schema.isGreaterThanOrEqualTo(0)
  payment: Payment
  tags: string[]
  note?: string
  createdAt: Date
}

error Declined {
  order: Order
  reason: "limit" | "fraud"
}

struct Category {
  name: string
  children: Category[]
}
```

## Fields

Fields are separated by newlines or commas. A field type is one of:

- `string`, `number`, `boolean`, `bigint`, `unknown`, `null`, `undefined`, `Date`, `URL`;
- a string, number or boolean literal, such as `"admin"`;
- a union or an array of field types, such as `"a" | "b"` or `Order[]`;
- the name of another `struct`, `enum`, `error` or schema-backed `type`.

Fields written on the line of `{` stay there when formatted, while they fit: `error NotFound { id: string }`.

`name?: T` makes a field optional. An object type such as `{ x: number }` is not a field type: declare a `struct`
for the nested shape and use its name. Functions, `Map` and other library classes are not field types: the compiler
reports `effect1005`. Describe such data with an `interface`, which has no schema.

## Constraints with `where`

`where` after a field type adds checks from Effect's `Schema` module, separated by commas. The checks apply to the
whole field type: `tags: string[] where Schema.isMinLength(1)` requires a non-empty array. `new` throws when a field
fails one, and `decode` fails with `SchemaError`. Common checks: `Schema.isInt()`, `Schema.isGreaterThanOrEqualTo(n)`,
`Schema.isLessThanOrEqualTo(n)`, `Schema.isBetween({ minimum, maximum })`, `Schema.isMinLength(n)`,
`Schema.isMaxLength(n)`, `Schema.isPattern(re)`, and `Schema.makeFilter(f)` for any other rule.

```effect
import { Schema } from "effect"

struct Account {
  name: string where Schema.isMinLength(1), Schema.isMaxLength(100)
  age: number where Schema.isInt(), Schema.isGreaterThanOrEqualTo(0)
}

type Email = string where Schema.isPattern(/^[^@\s]+@[^@\s]+$/)
type Even = number where Schema.makeFilter((n: number) => n % 2 === 0 || "must be even")
```

## Values

```effect
fn roundTrip(json: unknown) {
  const order = Order.decode(json)!
  const again = Order.encode(order)!
  const copy = new Order({ ...order, tags: ["copy"] })
  if (copy.total > 1000) { throw new Declined({ order: copy, reason: "limit" }) }
  return again
}
```

- `new Order({ … })` creates a `struct` or `error` value and checks its fields. Both are classes, so
  `x instanceof Order` works.
- Every `struct`, `enum`, `error` and schema-backed `type` has `decode(json)` and `encode(value)`, effects that fail
  with `SchemaError`; handle it with `catch (e: .SchemaError)`. In the JSON form, `Date` is an ISO string, `bigint`
  and `URL` are strings, and an optional field that holds `undefined` is `null`; `decode` accepts a missing key or
  `null` for it.
- An `error` value is thrown with `throw new Declined({ … })` and caught with `catch .Declined`.
- Variants are created with a call: `Payment.Cash()`, or `.Cash()` where the type is known. Each variant is a plain
  object with a `_tag`.

## `struct` or `Schema.Struct`

A `struct` is a `Schema.Class`, so its values are instances, made with `new` or `decode`. `encode` of a plain object
with the right fields, `User.encode({ id: "1", name: "Ann" })`, passes `tsc` and fails at run time with `SchemaError`.
Declare a `struct` for data the program creates. For plain objects, such as database rows or a library's options,
write a `Schema.Struct` in a `.ts` module and import it without `type`; then it is a field type too. One declared in
the `.effect` file works as a schema but is not a field type (`effect1005`).

```ts
// row.ts
import { Schema } from "effect";

export const Row = Schema.Struct({ id: Schema.String, total: Schema.Number });
export type Row = typeof Row.Type;
```

```effect
import { Schema } from "effect"
import { Row } from "./row.ts"

struct Page { rows: Row[], next?: string }

fn firstPage(json: unknown) {
  const rows = Schema.decodeUnknownEffect(Schema.Array(Row))(json)!
  return Page.encode(new Page({ rows }))!
}
```

## Getters

A `struct` or `error` can have getters: plain code that computes a value from the fields with `this`. They take no
parameters and are not part of the schema, so `new`, `decode` and `encode` see only the fields. A `message` getter
replaces an error's message, which logs and `Cause` show.

```effect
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

There are no methods, setters or `static` members: write a function that takes the value. A getter cannot share its
name with a field or replace another member of every error (`name`, `stack`, `cause`). Variants of an `enum` have only
fields.

## `type`

A `type` whose right side is built only from field types also gets a schema of the same name, so it can be used as a
field type and has `decode` and `encode`. Any other `type` is a plain TypeScript type.

A name on the right side counts as schema-backed if the file declares it as a `struct`, `enum`, `error` or
schema-backed `type`, or imports it without `type`. Import plain types from other modules with `import type`, or the
compiler treats them as schemas.

```effect
import type { Circle, Square } from "./shapes.ts"

type Reason = "limit" | "fraud"
type Shape = Circle | Square

error Refused { reason: Reason }
```

Here `Reason` has a schema and can be a field type; `Shape` is a plain type and cannot.
