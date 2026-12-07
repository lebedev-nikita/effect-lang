import { Effect } from "effect";
import { expect, test } from "vite-plus/test";

import * as R from "./fixtures/resources.effect";

const run = <A, E>(e: Effect.Effect<A, E>) => Effect.runPromise(e);

test("defer runs when the function exits", async () => {
  const log: string[] = [];
  expect(await run(R.build(log))).toBe("built");
  expect(log).toEqual(["build start", "build work", "build cleanup"]);
});

test("defer in a loop body runs on every iteration, also on continue and break", async () => {
  const log: string[] = [];
  await run(R.eachWithCleanup(["a", "skip", "b", "stop", "c"], log));
  expect(log).toEqual(["work a", "done a", "done skip", "work b", "done b", "done stop"]);
});

test("release closes with the caller's scope", async () => {
  const log: string[] = [];
  expect(await run(R.readFile("a.txt", log))).toBe("contents of a.txt");
  expect(log).toEqual(["open a.txt", "read a.txt", "close a.txt", "after scope"]);
  const log2: string[] = [];
  await run(R.copyFiles(["x", "y"], log2));
  expect(log2).toEqual(["open x", "open y", "copying", "close y", "close x", "copied"]);
});

test("each as the value of a scope", async () => {
  const log: string[] = [];
  expect(await run(R.readAll(["a", "b"], log))).toEqual(["A", "B"]);
  expect(log).toEqual(["open a", "open b", "reading", "close b", "close a"]);
});

test("each, each … par, for … par and par()", async () => {
  expect(await run(R.collectSequential(["a", "b"]))).toBe("AB");
  expect(await run(R.collectParallel(["a", "b", "c"]))).toEqual(["a", "b", "c"]);
  const log: string[] = [];
  expect(await run(R.reserveAll(["a", "x", "b"], log))).toBe(2);
  expect(await run(R.both())).toBe("ab");
});

test("defer and release with a service, and release on the next line", async () => {
  const log: string[] = [];
  const program = R.deferUsesAService(["a", "b"]).pipe(Effect.provideService(R.Journal, R.JournalInto(log)));
  expect(await run(program)).toBe(2);
  expect(log).toEqual(["done a", "done b", "scope done", "outer done"]);
  const log2: string[] = [];
  expect(await run(Effect.scoped(R.releaseOnTheNextLine(log2)))).toBe("long-name.txt");
  expect(log2).toEqual(["open long-name.txt", "close long-name.txt"]);
});

test("defer and release in one scope run in reverse order", async () => {
  const log: string[] = [];
  expect(await run(R.scopeOrder(log))).toBe("tx");
  expect(log).toEqual(["open db", "open tx", "work", "commit tx", "flush db", "close db"]);
});

test("variables assigned in a scope or beside a defer", async () => {
  expect(await run(R.assignedInScope([]))).toBe("1 true");
  const log: string[] = [];
  expect(await run(R.assignedBesideDefer(log))).toBe(1);
  expect(log).toEqual(["done"]);
});
