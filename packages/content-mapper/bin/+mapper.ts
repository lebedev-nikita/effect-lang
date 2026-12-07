// The content mapper process: reads framed JSON-RPC requests from stdin and answers on stdout.
// All protocol handling is in the WebAssembly module; this file only frames messages.
import { createRequire } from "node:module";

import { serve } from "./frame.ts";

const require = createRequire(import.meta.url);
const { handle } = require("@effect-lang/wasm") as { handle: (message: string) => string };

serve("effect-lang content mapper", handle);
