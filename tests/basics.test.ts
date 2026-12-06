import { Effect } from "effect";
import { expect, test } from "vite-plus/test";

import * as B from "./fixtures/basics.effect";

const run = <A, E>(e: Effect.Effect<A, E>) => Effect.runPromise(e);

test("plain functions return their last expression", () => {
  expect(B.double(2)).toBe(4);
  expect(B.triple(2)).toBe(6);
  expect(B.label(1)).toBe("item");
  expect(B.label(2)).toBe("items");
  expect(B.counter.next()).toBe(2);
});

test("fn runs effects and returns its last expression", async () => {
  expect(await run(B.add(1, 2))).toBe(3);
  expect(await run(B.sumAll([1, 2, 3]))).toBe(6);
  expect(await run(B.firstEven([1, 3, 4, 5]))).toBe(4);
  expect(await run(B.firstEven([1, 3]))).toBe(-1);
});

test("loops", async () => {
  expect(await run(B.countdown(2))).toEqual([2, 1, 0, 0, 20]);
});

test("if as a value", async () => {
  expect(await run(B.describe(500))).toBe("500 is big and items");
  expect(await run(B.describe(50))).toBe("50 is medium and items");
  expect(await run(B.describe(1))).toBe("1 is small and item");
  expect(await run(B.tail(1))).toBe("positive");
  expect(await run(B.noValue(1))).toBeUndefined();
});

test("void results", async () => {
  const log: string[] = [];
  expect(await run(B.logged(log))).toBeUndefined();
  expect(await run(B.voided(log))).toBeUndefined();
  expect(log).toEqual(["called", "called"]);
});

test("signatures", async () => {
  expect(await run(B.checked(5))).toBe("5");
  expect(await run(B.typedResult(true))).toEqual({ kind: "a" });
  expect(await run(B.typedResult(false))).toEqual({ kind: "b" });
});

test("templates, pipe and anonymous fn", async () => {
  expect(await run(B.template("ann"))).toBe("hello 3 ANN");
  const attempts = { count: 0 };
  expect(await run(B.retried(attempts))).toBe(3);
  expect(await run(B.anonymous(1))).toBe(2);
  expect(await run(B.nullish(undefined))).toBe("fallback");
  expect(await run(B.logical(true, false))).toBe("a only");
  expect(await run(B.logical(false, false))).toBe("other");
});
