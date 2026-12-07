// Data declarations, variants, `match` on them and `is`.
import { Cause, Effect, Exit } from "effect";
import { expect, test } from "vite-plus/test";

import * as D from "./fixtures/data.effect";

const run = <A, E>(e: Effect.Effect<A, E>) => Effect.runPromise(e);
const exit = <A, E>(e: Effect.Effect<A, E>) => Effect.runPromiseExit(e);
// spec: variants, match
test("variants and match", () => {
  expect(D.describe(D.Payment.Card({ last4: "1" }))).toBe("card 1");
  expect(D.describe(D.full)).toBe("transfer to DE00");
  expect(D.describe(D.cash)).toBe("cash");
  expect(D.describe(D.fullCash)).toBe("cash");
  expect(D.short(D.Payment.Card({ last4: "4242" }))).toBe("card …42");
  expect(D.short(D.cash)).toBe("other");
  expect(D.kind(D.full)).toBe("cashless");
  expect(D.status(201)).toBe("ok");
  expect(D.status(404)).toBe("missing");
  expect(D.status(500)).toBe("error");
  expect(D.narrow(D.cash)).toBe("cash");
  expect(D.narrow(D.full)).toBe("transfer to DE00");
  expect(D.narrow(D.Payment.Card({ last4: "9" }))).toBe("card 9");
});

// spec: data
test("struct with a nested enum, a date and constraints", async () => {
  const order = D.make("o1");
  expect(order).toBeInstanceOf(D.Order);
  const back = await run(D.roundTrip(order));
  expect(back).toBeInstanceOf(D.Order);
  expect(back.createdAt).toBeInstanceOf(Date);
  expect(back.payment).toEqual({ _tag: "Card", last4: "4242" });
  expect(() => new D.Order({ ...order, total: -1 })).toThrow();
});

// spec: data
test("errors are schemas too", async () => {
  const e = new D.Declined({ order: D.make("o2"), reason: "fraud" });
  const back = await run(D.declinedRoundTrip(e));
  expect(back).toBeInstanceOf(D.Declined);
  expect(back.order).toBeInstanceOf(D.Order);
});

// spec: data
test("decode for enums, aliases and constrained structs", async () => {
  expect(await run(D.decodePayment({ _tag: "Cash" }))).toEqual({ _tag: "Cash" });
  expect(Exit.isFailure(await exit(D.decodePayment({ _tag: "Crypto" })))).toBe(true);
  expect(await run(D.decodeReason("limit"))).toBe("limit");
  expect(Exit.isFailure(await exit(D.decodeReason("other")))).toBe(true);
  const contact = await run(
    D.decodeContact({
      name: "Ann",
      email: "a@b.c",
      balance: "12345678901234567890",
      site: "https://x.dev/",
    }),
  );
  expect(contact.balance).toBe(12345678901234567890n);
  expect(contact.site?.host).toBe("x.dev");
  expect(
    Exit.isFailure(await exit(D.decodeContact({ name: "", email: "a@b.c", balance: "1" }))),
  ).toBe(true);
  expect(
    Exit.isFailure(await exit(D.decodeContact({ name: "Ann", email: "nope", balance: "1" }))),
  ).toBe(true);
});

// spec: data
test("recursive declarations", async () => {
  const cat = await run(
    D.decodeCategory({
      name: "root",
      children: [{ name: "a", children: [], owner: { name: "Bob", posts: [] } }],
    }),
  );
  expect(cat.children[0]).toBeInstanceOf(D.Category);
  expect(cat.children[0]?.owner).toBeInstanceOf(D.Author);
  const author = await run(
    D.decodeAuthor({ name: "Ann", posts: [{ title: "Hi", author: { name: "Bob", posts: [] } }] }),
  );
  expect(author.posts[0]).toBeInstanceOf(D.Post);
  const tree = await run(
    D.decodeTree({
      _tag: "Branch",
      left: { _tag: "Leaf", value: 1 },
      right: { _tag: "Leaf", value: 2 },
    }),
  );
  expect(D.sum(tree)).toBe(3);
});

// spec: match
test("is after optional chaining", () => {
  expect(D.paysCash(undefined)).toBe(false);
  expect(D.paysCash({})).toBe(false);
  expect(D.paysCash({ payment: D.Payment.Cash() })).toBe(true);
});

// spec: match
test("a pattern may rebind the name of the matched value", () => {
  expect(D.evaluate(D.Expr.Neg({ e: D.Expr.Num({ n: 2 }) }))).toBe(-2);
});

// spec: match
test("several variants after is, and one binding for several patterns", () => {
  expect(D.cashless(D.Payment.Cash())).toBe(false);
  expect(D.cashless(D.Payment.Transfer({ iban: "DE1" }))).toBe(true);
  expect(D.account(D.Payment.Cash())).toBe("none");
  expect(D.account(D.Payment.Card({ last4: "4242" }))).toBe("4242");
  expect(D.account(D.Payment.Transfer({ iban: "DE1" }))).toBe("DE1");
  expect(D.tagOf(D.Payment.Transfer({ iban: "DE1" }))).toBe("Transfer");
  expect(D.tagOf(D.Payment.Cash())).toBe("Cash");
});

// spec: data
test("getters on a struct and an error", async () => {
  const m = new D.Money({ amount: 5, currency: "EUR" });
  expect(m.label).toBe("5.00 EUR");
  const decoded = await Effect.runPromise(D.Money.decode({ amount: 1, currency: "USD" }));
  expect(decoded.label).toBe("1.00 USD");
  expect(await Effect.runPromise(D.Money.encode(m))).toEqual({ amount: 5, currency: "EUR" });
  const missing = new D.Missing({ id: "o1" });
  expect(missing.message).toBe("o1 is missing");
  const failed = await Effect.runPromiseExit(Effect.fail(missing));
  expect(String(failed)).toContain("o1 is missing");
});

// spec: match, variants
test("is on errors, a short form as an argument, and a constructor as a function", () => {
  expect(D.isMissing(new D.Missing({ id: "1" }))).toBe(true);
  expect(D.viaArgument()).toBe("Cash");
  expect(D.cards.map((c) => c._tag)).toEqual(["Card", "Card"]);
});

// spec: data
test("the JSON form of dates, bigints, URLs and missing optional values", async () => {
  const event = new D.Event({
    at: new Date(0),
    id: 12n,
    url: new URL("https://x.test/a"),
    note: undefined,
  });
  const json = await run(D.Event.encode(event));
  expect(json).toEqual({
    at: "1970-01-01T00:00:00.000Z",
    id: "12",
    url: "https://x.test/a",
    note: null,
  });
  const back = await run(
    D.Event.decode({
      at: "1970-01-01T00:00:00.000Z",
      id: "12",
      url: "https://x.test/a",
      note: null,
    }),
  );
  expect(back.id).toBe(12n);
  expect(back.at.getTime()).toBe(0);
  expect(back.note).toBeUndefined();
  const failed = await exit(D.Event.decode({}));
  expect(Exit.isFailure(failed) && Cause.squash(failed.cause)).toMatchObject({
    _tag: "SchemaError",
  });
});

// spec: data
test("a constraint on an array field, and boolean, unknown and error fields", async () => {
  const problem = new D.Missing({ id: "x" });
  const basket = new D.Basket({ items: ["a"], paid: true, extra: { any: 1 }, problem });
  expect(basket.problem?.message).toBe("x is missing");
  expect(() => new D.Basket({ items: [], paid: false, extra: null })).toThrow();
  const empty = await exit(D.Basket.decode({ items: [], paid: false, extra: null }));
  expect(Exit.isFailure(empty)).toBe(true);
});
