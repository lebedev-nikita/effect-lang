// Reads JSON-RPC messages framed with `Content-Length` headers from stdin, passes each to
// `handle`, and writes its response, if any, framed the same way to stdout.
export const serve = (name: string, handle: (message: string) => string): void => {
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
      const match = /Content-Length:\s*(\d+)/i.exec(
        buffer.subarray(0, headerEnd).toString("ascii"),
      );
      if (match === null) {
        process.stderr.write(`${name}: missing Content-Length header\n`);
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
  process.stdin.on("end", () => process.exit(0));
};
