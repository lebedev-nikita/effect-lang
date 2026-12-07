import { Cause, Effect, Exit, Option } from "effect";
import { expect, test } from "vite-plus/test";

import * as E from "./fixtures/errors.effect";

const run = <A, Er>(e: Effect.Effect<A, Er>) => Effect.runPromise(e);
const exit = <A, Er>(e: Effect.Effect<A, Er>) => Effect.runPromiseExit(e);

test("tagged catch arms", async () => {
  expect(await run(E.lookup("1"))).toBe("user 1");
  expect(await run(E.lookup("missing"))).toBe("guest");
  expect(await run(E.lookup("slow"))).toBe("timed out after 5");
  const refused = await exit(E.lookup("banned"));
  expect(Exit.isFailure(refused) && Cause.squash(refused.cause)).toBeInstanceOf(E.Refused);
});

test("catch-all and several tags in one arm", async () => {
  expect(await run(E.lookupOrNull("missing"))).toBeNull();
  expect(await run(E.lookupOrNull("1"))).toBe("user 1");
  expect(await run(E.either("missing"))).toBe("soft failure");
  expect(await run(E.either("slow"))).toBe("soft failure");
});

test("panic is a defect, not a typed error", async () => {
  const result = await exit(E.lookupOrNull("boom"));
  expect(Exit.isFailure(result) && Cause.hasDies(result.cause)).toBe(true);
});

test("statement try, early return in a value try, and try at the end", async () => {
  expect(await run(E.assigned("1"))).toBe("USER 1");
  expect(await run(E.assigned("missing"))).toBe("GUEST");
  expect(await run(E.early("root"))).toBe("admin");
  expect(await run(E.early("1"))).toBe("hello, user 1");
  expect(await run(E.early("12345"))).toBe("hello, long");
  expect(await run(E.early("missing"))).toBe("hello, guest");
  expect(await run(E.tailTry("1"))).toBe("user 1");
  expect(await run(E.tailTry("missing"))).toBeNull();
});

test("return from inside catch leaves the function", async () => {
  expect(await run(E.greeting("1"))).toBe("hello, user 1");
  expect(await run(E.greeting("missing"))).toBe("hello, stranger");
  expect(await run(E.greeting("banned"))).toBe("go away");
});

test("the try marker and catch-all catch exceptions", async () => {
  expect(await run(E.parse('{"a":1}'))).toEqual({ a: 1 });
  const bad = await exit(E.parse("{"));
  expect(Exit.isFailure(bad)).toBe(true);
  expect(await run(E.parseOrDefault('{"n":7}'))).toBe(7);
  expect(await run(E.parseOrDefault("{"))).toBe("UnknownError");
});

test("break, continue and return inside try in a loop", async () => {
  expect(await run(E.firstFound(["1", "missing", "2"]))).toBe("user 1,user 2");
  expect(await run(E.firstFound(["1", "banned", "2"]))).toBe("user 1");
  expect(await run(E.firstFound(["1", "slow", "2"]))).toBe("timeout");
});

test("await, await.signal and interruption", async () => {
  expect(await run(E.fetchValue("a"))).toBe("A");
  const failing = await exit(E.fetchFailing());
  expect(Exit.isFailure(failing)).toBe(true);
  const timedOut = await exit(E.withTimeout());
  expect(Exit.isFailure(timedOut)).toBe(true);
  expect(await run(E.deadline("1"))).toBe("user 1");
});

test("one binding for several tags, and throw as a match arm", async () => {
  expect(await run(E.failure("missing"))).toBe("NotFound");
  expect(await run(E.failure("slow"))).toBe("Timeout");
  expect(await run(E.failure("banned"))).toBe("spam");
  expect(await run(E.required(Option.some("a")))).toBe("A");
  const missing = await exit(E.required(Option.none()));
  expect(Exit.isFailure(missing) && Cause.squash(missing.cause)).toBeInstanceOf(E.NotFound);
});

test("panic in a plain function is a defect that no catch handles", async () => {
  expect(await run(E.positiveOrZero(2))).toBe(2);
  const caught = await exit(E.positiveOrZero(-1));
  expect(Exit.isFailure(caught) && Cause.hasDies(caught.cause)).toBe(true);
  const marked = await exit(E.positiveMarked(-1));
  expect(Exit.isFailure(marked) && Cause.hasDies(marked.cause)).toBe(true);
  expect(() => E.positiveOrNull(-1)).toThrow("not positive");
  expect(E.positiveOrNull(3)).toBe(3);
  const later = await exit(E.positiveLater(-1));
  expect(Exit.isFailure(later) && Cause.squash(later.cause)).toBeInstanceOf(RangeError);
  expect(await run(E.positiveLater(4))).toBe(4);
});

test("variables assigned inside try keep their types and values", async () => {
  expect(await run(E.assignedEverywhere("1"))).toBe("USER 1");
  expect(await run(E.assignedEverywhere("slow"))).toBe("GUEST");
  expect(await run(E.lastFound(["1", "missing", "2"]))).toBe("user 2 2");
  expect(await run(E.lastFound(["1", "stop", "2"]))).toBe("user stop 2");
  expect(await run(E.lastFound(["1", "slow", "2"]))).toBe("timeout 1");
  expect(await run(E.lastFound(["missing"]))).toBe("undefined 0");
  expect(await run(E.nestedAssign("1"))).toBe("USER 1 1");
  expect(await run(E.nestedAssign("missing"))).toBe("GUEST 2");
  expect(await run(E.nestedAssign("slow"))).toBe("SLOW 3");
});
