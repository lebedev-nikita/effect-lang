import { EventEmitter } from "node:events";

import { Effect } from "effect";
import { expect, test } from "vite-plus/test";

import * as I from "./fixtures/interop.effect";

test("plain functions use JavaScript exceptions", () => {
  expect(I.safeParse('{"a":1}')).toEqual({ value: { a: 1 }, log: ["work", "cleanup"] });
  const bad = I.safeParse("{");
  expect(bad.value).toBeNull();
  expect(bad.log[0]).toMatch(/SyntaxError/);
  expect(I.sorted([3, 1, 2])).toEqual([1, 2, 3]);
  expect(() => I.unwrap(undefined)).toThrow("no value");
  expect(I.unwrap("x")).toBe("x");
});

test("Effect.callback and a runtime at the edge", async () => {
  expect(await Effect.runPromise(I.nextTick("later"))).toBe("later");
  const emitter = new EventEmitter();
  const replies: string[] = [];
  const runtime = I.listen(emitter, replies);
  emitter.emit("message", "Ann");
  await new Promise((r) => setTimeout(r, 20));
  expect(replies).toEqual(["Hello, Ann!"]);
  await runtime.dispose();
});
