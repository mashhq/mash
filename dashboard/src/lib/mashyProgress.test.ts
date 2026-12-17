import { afterEach, describe, expect, it } from "vitest";
import { mashy } from "./mashy.svelte";
import { install } from "./transport";

afterEach(() => {
  mashy.clear();
  install((path, init) => fetch(path, init));
});

function conversation() {
  let controller: ReadableStreamDefaultController<Uint8Array> | undefined;
  install(() =>
    Promise.resolve(
      new Response(
        new ReadableStream<Uint8Array>({
          start(value) {
            controller = value;
          },
        }),
      ),
    ),
  );
  return {
    send(event: unknown) {
      controller?.enqueue(new TextEncoder().encode(`data: ${JSON.stringify(event)}\n\n`));
    },
    close() {
      controller?.close();
    },
  };
}

const snapshot = {
  phase: "writing",
  interpretation: "Demo decisions",
  steps: [],
  parts: [{ text: "A provisional checked claim.", rung: 0, citations: [], figures: [] }],
};

describe("Mashy's question progress", () => {
  it("replaces drafts, clears on correction, and keeps only the outer answer", async () => {
    const wire = conversation();
    const work = mashy.ask("What did we decide?", undefined);
    wire.send({ type: "question_progress", snapshot });
    await expect.poll(() => mashy.progress?.parts.length).toBe(1);
    wire.send({ type: "question_progress", snapshot: { ...snapshot, parts: [] } });
    await expect.poll(() => mashy.progress?.parts.length).toBe(0);
    wire.send({ type: "question_progress", snapshot });
    await expect.poll(() => mashy.progress?.parts.length).toBe(1);
    wire.send({ type: "text", delta: "The final answer." });
    await expect.poll(() => mashy.answer).toBe("The final answer.");
    expect(mashy.progress).toBeNull();
    wire.send({ type: "done", partial: false });
    await work;
    expect(mashy.turns.at(-1)?.content).toBe("The final answer.");
    expect(mashy.progress).toBeNull();
  });

  it.each(["failed", "disconnect", "stop"])("drops provisional parts on %s", async (ending) => {
    const wire = conversation();
    const work = mashy.ask("What did we decide?", undefined);
    wire.send({ type: "question_progress", snapshot });
    await expect.poll(() => mashy.progress?.parts.length).toBe(1);
    if (ending === "failed")
      wire.send({ type: "failed", reason: "failed", message: "Could not finish." });
    else if (ending === "disconnect") wire.close();
    else mashy.stop();
    await work;
    expect(mashy.progress).toBeNull();
    expect(mashy.turns).toHaveLength(1);
    expect(mashy.note?.kind).toBe(ending === "stop" ? "stopped" : "error");
  });
});
