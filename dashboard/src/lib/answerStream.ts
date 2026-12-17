/** Read the dashboard's bounded SSE answers. `heard` returns true at a terminal event.
 * This owns the reader, including cancellation when the consumer stops or throws. */
export async function answerStream(
  body: ReadableStream<Uint8Array<ArrayBuffer>>,
  signal: AbortSignal,
  heard: (data: string) => boolean,
): Promise<void> {
  const reader = body.pipeThrough(new TextDecoderStream()).getReader();
  const abort = () => {
    void reader.cancel().catch(() => {});
  };
  signal.addEventListener("abort", abort, { once: true });
  let pending = "";
  let data: string[] = [];
  let size = 0;
  const limit = 2 * 1024 * 1024;
  try {
    for (;;) {
      signal.throwIfAborted();
      const { value, done } = await reader.read();
      signal.throwIfAborted();
      if (done) throw new Error("The connection closed before the answer finished.");
      pending += value;
      let end = pending.indexOf("\n");
      while (end >= 0) {
        const line = pending.slice(0, end).replace(/\r$/, "");
        pending = pending.slice(end + 1);
        if (line === "") {
          if (data.length && heard(data.join("\n"))) return;
          data = [];
          size = 0;
        } else if (line.startsWith("data:")) {
          const field = line.slice(5).replace(/^ /, "");
          size += field.length + 1;
          if (size > limit) throw new Error("The answer event exceeded the size limit.");
          data.push(field);
        }
        end = pending.indexOf("\n");
      }
      if (pending.length + size > limit)
        throw new Error("The answer event exceeded the size limit.");
    }
  } finally {
    signal.removeEventListener("abort", abort);
    await reader.cancel().catch(() => {});
    reader.releaseLock();
  }
}
