import { afterEach, describe, expect, it } from "vitest";
import { mashy } from "./mashy.svelte";
import { install } from "./transport";

afterEach(() => {
  mashy.clear();
  install((path, init) => fetch(path, init));
});

function conversation() {
  let controller: ReadableStreamDefaultController<Uint8Array> | undefined;
  const requests: unknown[] = [];
  install((_path, init) => {
    requests.push(JSON.parse(String(init.body)));
    return Promise.resolve(
      new Response(
        new ReadableStream<Uint8Array>({
          start(value) {
            controller = value;
          },
        }),
      ),
    );
  });
  return {
    requests,
    send(event: unknown) {
      controller?.enqueue(new TextEncoder().encode(`data: ${JSON.stringify(event)}\n\n`));
    },
    close() {
      controller?.close();
    },
  };
}

describe("Mashy's direct tool conversation", () => {
  it("clears text before a lookup and keeps the final answer", async () => {
    const wire = conversation();
    const work = mashy.ask("What did we decide?", undefined);
    wire.send({ type: "text", delta: "I will look up the decision." });
    await expect.poll(() => mashy.answer).toBe("I will look up the decision.");
    wire.send({ type: "searching" });
    await expect.poll(() => mashy.phase).toBe("searching");
    expect(mashy.answer).toBe("");
    wire.send({ type: "text", delta: "The final answer." });
    await expect.poll(() => mashy.answer).toBe("The final answer.");
    wire.send({ type: "done", partial: false });
    await work;
    expect(mashy.turns.at(-1)?.content).toBe("The final answer.");
  });

  it.each(["failed", "disconnect", "stop"])("ends a pending lookup on %s", async (ending) => {
    const wire = conversation();
    const work = mashy.ask("What did we decide?", undefined);
    wire.send({ type: "searching" });
    await expect.poll(() => mashy.phase).toBe("searching");
    if (ending === "failed")
      wire.send({ type: "failed", reason: "failed", message: "Could not finish." });
    else if (ending === "disconnect") wire.close();
    else mashy.stop();
    await work;
    expect(mashy.phase).toBe("idle");
    expect(mashy.turns).toHaveLength(1);
    expect(mashy.note?.kind).toBe(ending === "stop" ? "stopped" : "error");
  });

  it("keeps the previous chat for follow-ups taken off its page", async () => {
    const wire = conversation();
    const chat = { id: "ports", title: "Port choice" };
    const first = mashy.ask("Why did we choose this port?", chat);
    wire.send({ type: "done", partial: false });
    await first;
    const follow = mashy.ask("What happened after that?", undefined);
    wire.send({ type: "done", partial: false });
    await follow;
    expect(wire.requests[1]).toMatchObject({ open_chat: chat });
    mashy.clear();
    expect(mashy.contextFor()).toBeUndefined();
  });

  it("retries with the original passage and its source chat", async () => {
    const wire = conversation();
    const chat = { id: "ports", title: "Port choice" };
    mashy.about("The original words", chat);
    const first = mashy.ask("Why did we choose this?", { id: "other-screen" });
    wire.send({ type: "failed", reason: "failed", message: "Could not finish." });
    await first;
    mashy.about("A new selection", { id: "new-screen" });
    const retry = mashy.retry();
    wire.send({ type: "done", partial: false });
    await retry;
    expect(wire.requests[1]).toMatchObject({
      open_chat: chat,
      passage: "The original words",
    });
  });
});
