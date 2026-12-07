import { expect, test } from "vite-plus/test";

import { run } from "./fixtures/greeting.effect";

// spec: services, try
test("a handled error becomes the fallback value", async () => {
  expect(await run("1")).toBe("hello, admin Ann");
  expect(await run("404")).toBe("hello, stranger");
});
