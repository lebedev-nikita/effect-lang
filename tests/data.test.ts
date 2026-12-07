// Data declarations, variants, `match` on them and `is`.
import { Effect, Exit } from "effect";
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
