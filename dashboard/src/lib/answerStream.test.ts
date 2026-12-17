import { describe, expect, it } from "vitest";
import { answerStream } from "./answerStream";

function stream(pieces: string[], close = true) {
  let cancelled = false;
  const body = new ReadableStream<Uint8Array<ArrayBuffer>>({
    start(controller) {
      for (const piece of pieces) controller.enqueue(new TextEncoder().encode(piece));
      if (close) controller.close();
    },
    cancel() {
      cancelled = true;
    },
  });
  return { body, cancelled: () => cancelled };
}

describe("answer streams", () => {
  it("joins SSE data lines and split CRLF frames, ignoring keepalives", async () => {
    const source = stream(
      [": keepalive\r\n\r\nda", "ta: first\r\ndata: second\r", "\n\r\ndata: done\n\n"],
      false,
    );
    const events: string[] = [];
    await answerStream(source.body, new AbortController().signal, (data) => {
      events.push(data);
      return data === "done";
    });
    expect(events).toEqual(["first\nsecond", "done"]);
    expect(source.cancelled()).toBe(true);
  });

  it("refuses an EOF before a terminal event, including an incomplete frame", async () => {
    for (const pieces of [["data: draft\n\n"], ["data: done\n"]]) {
      await expect(
        answerStream(stream(pieces).body, new AbortController().signal, () => false),
      ).rejects.toThrow("before the answer finished");
    }
  });

  it("bounds both a pending line and a multi-line event", async () => {
    for (const piece of [
      "x".repeat(2 * 1024 * 1024 + 1),
      `data: ${"x".repeat(1024 * 1024)}\n`.repeat(3),
    ]) {
      const source = stream([piece], false);
      await expect(
        answerStream(source.body, new AbortController().signal, () => false),
      ).rejects.toThrow("size limit");
      expect(source.cancelled()).toBe(true);
    }
  });

  it("cancels a stalled reader when the caller aborts", async () => {
    const source = stream([], false);
    const controller = new AbortController();
    const reading = answerStream(source.body, controller.signal, () => false);
    controller.abort();
    await expect(reading).rejects.toMatchObject({ name: "AbortError" });
    expect(source.cancelled()).toBe(true);
  });

  it("cancels when the consumer rejects an event", async () => {
    const source = stream(["data: invalid\n\n"], false);
    await expect(
      answerStream(source.body, new AbortController().signal, () => {
        throw new Error("invalid answer");
      }),
    ).rejects.toThrow("invalid answer");
    expect(source.cancelled()).toBe(true);
  });
});
