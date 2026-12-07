// `defer`, `release` and `scope`.
import { Cause, Effect, Exit } from "effect";
import { expect, test } from "vite-plus/test";

import * as R from "./fixtures/resources.effect";

const run = <A, E>(e: Effect.Effect<A, E>) => Effect.runPromise(e);
// spec: resources
test("defer runs when the function exits", async () => {
  const log: string[] = [];
  expect(await run(R.build(log))).toBe("built");
  expect(log).toEqual(["build start", "build work", "build cleanup"]);
});

// spec: resources
test("a scope in a loop body cleans up on every iteration, also on continue and break", async () => {
  const log: string[] = [];
  await run(R.eachWithCleanup(["a", "skip", "b", "stop", "c"], log));
  expect(log).toEqual(["work a", "done a", "done skip", "work b", "done b", "done stop"]);
});

// spec: resources
test("release closes with the caller's scope", async () => {
  const log: string[] = [];
  expect(await run(R.readFile("a.txt", log))).toBe("contents of a.txt");
  expect(log).toEqual(["open a.txt", "read a.txt", "close a.txt", "after scope"]);
  const log2: string[] = [];
  await run(R.copyFiles(["x", "y"], log2));
  expect(log2).toEqual(["open x", "open y", "copying", "close y", "close x", "copied"]);
});

// spec: resources, values
test("each as the value of a scope", async () => {
  const log: string[] = [];
  expect(await run(R.readAll(["a", "b"], log))).toEqual(["A", "B"]);
  expect(log).toEqual(["open a", "open b", "reading", "close b", "close a"]);
});

// spec: resources
test("defer and release with a service, and release on the next line", async () => {
  const log: string[] = [];
  const program = R.deferUsesAService(["a", "b"]).pipe(
    Effect.provideService(R.Journal, R.JournalInto(log)),
  );
  expect(await run(program)).toBe(2);
  expect(log).toEqual(["done a", "done b", "scope done", "outer done"]);
  const log2: string[] = [];
  const name = "a-file-name-long-enough-to-move-the-release.txt";
  expect(await run(Effect.scoped(R.releaseOnTheNextLine(log2)))).toBe(name);
  expect(log2).toEqual([`open ${name}`, `close ${name}`]);
});

// spec: resources
test("defer and release in one scope run in reverse order", async () => {
  const log: string[] = [];
  expect(await run(R.scopeOrder(log))).toBe("tx");
  expect(log).toEqual(["open db", "open tx", "work", "commit tx", "flush db", "close db"]);
});

// spec: resources, blocks
test("a scope gives a value, and a defer reports through a Ref", async () => {
  expect(await run(R.measuredInScope([]))).toBe("1 true");
});

// spec: resources
test("a failing defer or release is a defect, and a release body runs an effect", async () => {
  const deferred = await Effect.runPromiseExit(R.failingDefer());
  expect(Exit.isFailure(deferred) && Cause.hasDies(deferred.cause)).toBe(true);
  const released = await Effect.runPromiseExit(Effect.scoped(R.failingRelease()));
  expect(Exit.isFailure(released) && Cause.hasDies(released.cause)).toBe(true);
  const log: string[] = [];
  expect(await run(Effect.scoped(R.releaseWithEffect(log)))).toBe("handle");
  expect(log).toEqual(["released"]);
});
