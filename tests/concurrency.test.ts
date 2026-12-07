// `each`, `each … par`, `for … par` and `par()`.
import { Effect } from "effect";
import { expect, test } from "vite-plus/test";

import * as P from "./fixtures/concurrency.effect";

const run = <A, E>(e: Effect.Effect<A, E>) => Effect.runPromise(e);
// spec: par
test("each", async () => {
  expect(P.evens([1, 2, 3, 4, 12, 6])).toEqual([20, 40]);
  expect(await run(P.doubled([1, 2]))).toEqual([2, 4]);
  expect(await run(P.doubledPar([0, 1, 2]))).toEqual([2, 4]);
});

// spec: par
test("each, each … par, for … par and par()", async () => {
  expect(await run(P.collectSequential(["a", "b"]))).toBe("AB");
  expect(await run(P.collectParallel(["a", "b", "c"]))).toEqual(["a", "b", "c"]);
  const log: string[] = [];
  expect(await run(P.reserveAll(["a", "x", "b"], log))).toBe(2);
  expect(await run(P.both())).toBe("ab");
});
