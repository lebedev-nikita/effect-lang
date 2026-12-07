// Lets Node, Deno and Bun import .effect files, as `node --import @effect-lang/core/register
// app.effect` does. Each file is compiled in memory when it is loaded; nothing is written to disk.
// A namespace import: Bun's `node:module` has neither function.
import * as nodeModule from "node:module";
import { fileURLToPath } from "node:url";

import { load } from "./compile.ts";

interface BunRuntime {
  plugin(plugin: {
    name: string;
    setup(build: {
      onLoad(
        options: { filter: RegExp },
        load: (args: { path: string }) => { contents: string; loader: "ts" },
      ): void;
    }): void;
  }): void;
}

const bun = (globalThis as { Bun?: BunRuntime }).Bun;

if (bun !== undefined) {
  // Bun ignores the source map, so its stack traces show lines of the generated code:
  // https://github.com/oven-sh/bun/issues/6173
  bun.plugin({
    name: "effect-lang",
    setup(build) {
      build.onLoad({ filter: /\.effect$/ }, ({ path }) => ({ contents: load(path), loader: "ts" }));
    },
  });
} else {
  // Node takes TypeScript from a hook and strips its types as for a .ts file. Deno takes only
  // JavaScript, and maps stack traces without being asked.
  const deno = process.versions["deno"] !== undefined;
  if (!deno) process.setSourceMapsEnabled(true);
  nodeModule.registerHooks({
    load(url, context, nextLoad) {
      const file = new URL(url);
      if (file.protocol !== "file:" || !file.pathname.endsWith(".effect")) {
        return nextLoad(url, context);
      }
      const source = load(fileURLToPath(file));
      return deno
        ? { format: "module", source: nodeModule.stripTypeScriptTypes(source), shortCircuit: true }
        : { format: "module-typescript", source, shortCircuit: true };
    },
  });
}
