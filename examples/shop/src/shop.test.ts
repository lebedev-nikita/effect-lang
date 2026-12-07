// The services are replaced per test: each one builds the layers for the case it checks.
import { Effect, Layer } from "effect";
import { expect, test } from "vite-plus/test";

import { CatalogMemory, PaymentsLimit, StockMemory } from "./memory.effect";
import { checkout, Item, Payment } from "./shop.effect";

const catalog = CatalogMemory([
  new Item({ sku: "tea", name: "Tea", price: 4 }),
  new Item({ sku: "kettle", name: "Kettle", price: 40 }),
]);

const shop = (counts: Record<string, number>, limit = 100) =>
  Layer.mergeAll(catalog, StockMemory(counts), PaymentsLimit(limit));

const card = Payment.Card({ last4: "4242" });

test("sells what is in stock and skips the rest", async () => {
  const receipt = await Effect.runPromise(
    checkout(["tea", "kettle"], card).pipe(Effect.provide(shop({ tea: 1, kettle: 0 }))),
  );
  expect(receipt.items.map((item) => item.sku)).toEqual(["tea"]);
  expect(receipt.skipped).toEqual(["kettle"]);
  expect(receipt.total).toBe(4);
});

test("a declined payment puts the items back", async () => {
  const twice = Effect.gen(function* () {
    const declined = yield* Effect.flip(checkout(["kettle"], card));
    const receipt = yield* checkout(["kettle"], Payment.Cash());
    return { declined, receipt };
  });
  // One kettle in stock: the second checkout succeeds only if the first one returned it.
  const { declined, receipt } = await Effect.runPromise(
    twice.pipe(Effect.provide(shop({ kettle: 1 }, 30))),
  );
  expect(declined._tag).toBe("Declined");
  expect(receipt.paidWith).toBe("cash");
});

test("an order with nothing in stock fails with EmptyOrder", async () => {
  const error = await Effect.runPromise(
    Effect.flip(checkout(["tea"], card)).pipe(Effect.provide(shop({}))),
  );
  expect(error._tag).toBe("EmptyOrder");
});
