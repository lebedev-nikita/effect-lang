// The content mapper process: reads framed JSON-RPC requests from stdin and answers on stdout.
// All protocol handling is in the WebAssembly module; this file only frames messages.
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const { handle } = require("@effect-lang/wasm") as { handle: (message: string) => string };

let buffer = Buffer.alloc(0);

const send = (message: string): void => {
  const body = Buffer.from(message, "utf8");
  process.stdout.write(`Content-Length: ${body.length}\r\n\r\n`);
  process.stdout.write(body);
};

process.stdin.on("data", (chunk: Buffer) => {
  buffer = Buffer.concat([buffer, chunk]);
  for (;;) {
    const headerEnd = buffer.indexOf("\r\n\r\n");
    if (headerEnd === -1) return;
    const match = /Content-Length:\s*(\d+)/i.exec(buffer.subarray(0, headerEnd).toString("ascii"));
    if (match === null) {
      process.stderr.write("effect-lang content mapper: missing Content-Length header\n");
      process.exit(1);
    }
    const length = Number(match[1]);
    const start = headerEnd + 4;
    if (buffer.length < start + length) return;
    const message = buffer.subarray(start, start + length).toString("utf8");
    buffer = buffer.subarray(start + length);
    const response = handle(message);
    if (response !== "") send(response);
  }
});
