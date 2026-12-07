// A language server that formats .effect files, for editors that format through the Language
// Server Protocol. The protocol is handled in the WebAssembly module; this file frames messages
// and reads the Prettier or Oxfmt configuration files that the formatter asks for.
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";

import { serve } from "./frame.ts";

const require = createRequire(import.meta.url);
const { handleFormat } = require("@effect-lang/wasm") as {
  handleFormat: (message: string, readFile: (path: string) => string | undefined) => string;
};

const readFile = (path: string): string | undefined => {
  try {
    return readFileSync(path, "utf8");
  } catch {
    return undefined;
  }
};

serve("effect-lang format server", (message) => {
  const response = handleFormat(message, readFile);
  if (message.includes('"exit"') && JSON.parse(message).method === "exit") process.exit(0);
  return response;
});
