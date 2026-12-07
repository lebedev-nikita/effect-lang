// A language server that formats .effect files, for editors that format through the Language
// Server Protocol. The protocol is handled in @effect-lang/core, which also reads the Prettier or
// Oxfmt configuration; this file only frames messages.
import { createRequire } from "node:module";

import { serve } from "./frame.ts";

const { handleFormat } = createRequire(import.meta.url)(
  "@effect-lang/core",
) as typeof import("@effect-lang/core");

serve("effect-lang format server", (message) => {
  const response = handleFormat(message);
  if (message.includes('"exit"') && JSON.parse(message).method === "exit") process.exit(0);
  return response;
});
