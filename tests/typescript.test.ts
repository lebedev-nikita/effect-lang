// TypeScript that compiles to itself, and code that meets TypeScript and JavaScript libraries.
import { EventEmitter } from "node:events";

import { Effect } from "effect";
import { expect, test } from "vite-plus/test";

import * as F from "./fixtures/functions.effect";
import * as T from "./fixtures/typescript.effect";

const run = <A, E>(e: Effect.Effect<A, E>) => Effect.runPromise(e);
// spec: typescript
test("plain functions", () => {
  expect(T.double(2)).toBe(4);
  expect(T.triple(2)).toBe(6);
  expect(T.label(1)).toBe("item");
  expect(T.label(2)).toBe("items");
  expect(T.counter.next()).toBe(2);
  expect(T.modes).toEqual(["read", "write"]);
});

// spec: typescript
test("strict equality", () => {
  expect(T.isNull(null)).toBe(true);
  expect(T.isNull(undefined)).toBe(false);
  expect(T.differs(1, "1")).toBe(true);
  expect(T.differs("a", "a")).toBe(false);
});

// spec: typescript
test("type arguments with object types, and comparisons", () => {
  expect(T.context).toEqual({ root: "/", directory: "src" });
  expect(T.between(1, 2, 0)).toBe(true);
  expect(T.between(2, 1, 0)).toBe(false);
});

// spec: typescript
test("conditional operator", async () => {
  expect(await run(T.describe(500))).toBe("500 is big and items");
  expect(await run(T.describe(50))).toBe("50 is medium and items");
  expect(await run(T.describe(1))).toBe("1 is small and item");
  expect(await run(F.conditional(true))).toBe(2);
  expect(await run(F.conditional(false))).toBe(0);
});

// spec: typescript
test("truthiness and assignment as an expression", async () => {
  expect(await run(T.truthy("abc"))).toBe(3);
  expect(await run(T.truthy(""))).toBe(0);
  expect(await run(T.truthy(undefined))).toBe(-1);
  expect(await run(F.chained())).toEqual([2, 3, 2]);
});

// spec: typescript, throw
test("plain functions use JavaScript exceptions", () => {
  expect(T.safeParse('{"a":1}')).toEqual({ value: { a: 1 }, log: ["work", "cleanup"] });
  const bad = T.safeParse("{");
  expect(bad.value).toBeNull();
  expect(bad.log[0]).toMatch(/SyntaxError/);
  expect(T.sorted([3, 1, 2])).toEqual([1, 2, 3]);
  expect(() => T.unwrap(undefined)).toThrow("no value");
  expect(T.unwrap("x")).toBe("x");
});

// spec: typescript, services
test("Effect.callback and a runtime at the edge", async () => {
  expect(await Effect.runPromise(T.nextTick("later"))).toBe("later");
  const emitter = new EventEmitter();
  const replies: string[] = [];
  const runtime = T.listen(emitter, replies);
  emitter.emit("message", "Ann");
  await new Promise((r) => setTimeout(r, 20));
  expect(replies).toEqual(["Hello, Ann!"]);
  await runtime.dispose();
});
