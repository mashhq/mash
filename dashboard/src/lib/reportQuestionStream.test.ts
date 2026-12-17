import { afterEach, describe, expect, it } from "vitest";
import { demoQuestionAnswer } from "../demo/questionAnswer";
import { reportQuestionStream } from "./reportQuestionStream";
import { install } from "./transport";

afterEach(() => install((path, init) => fetch(path, init)));

const request = {
  id: "demo",
  expected_revision: 1,
  expected_scope_key: "scope",
  section_id: "question",
  consent: true,
  approved: null,
  alternative: null,
};
const answered = { answer: demoQuestionAnswer("Demo question"), revision: 2 };
const snapshot = {
  phase: "writing",
  interpretation: "Demo question",
  steps: [],
  parts: answered.answer.parts,
};

function wire(events: unknown[], closed = true) {
  let controller: ReadableStreamDefaultController<Uint8Array> | undefined;
  let cancelled = false;
  const encode = (event: unknown) => new TextEncoder().encode(`data: ${JSON.stringify(event)}\n\n`);
  install((path, init) => {
    expect(path).toBe("/api/insights/documents/question/stream");
    expect(JSON.parse(String(init.body))).toEqual(request);
    return Promise.resolve(
      new Response(
        new ReadableStream<Uint8Array>({
          start(value) {
            controller = value;
            for (const event of events) value.enqueue(encode(event));
            if (closed) value.close();
          },
          cancel() {
            cancelled = true;
          },
        }),
        { headers: { "Content-Type": "text/event-stream" } },
      ),
    );
  });
  return {
    send: (event: unknown) => controller?.enqueue(encode(event)),
    cancelled: () => cancelled,
  };
}

describe("a streamed report question", () => {
  it("shows replacement parts before completion and returns only the terminal answer", async () => {
    const source = wire([{ type: "progress", snapshot }], false);
    const parts: number[] = [];
    const work = reportQuestionStream(request, new AbortController().signal, (value) =>
      parts.push(value.parts.length),
    );
    await expect.poll(() => parts).toEqual([answered.answer.parts.length]);
    source.send({ type: "progress", snapshot: { ...snapshot, parts: [] } });
    await expect.poll(() => parts).toEqual([answered.answer.parts.length, 0]);
    source.send({ type: "done", answered });
    await expect(work).resolves.toEqual(answered);
    expect(source.cancelled()).toBe(true);
  });

  it("keeps a budget as a terminal answer without approving it", async () => {
    const waiting = { answer: demoQuestionAnswer("Demo question", "waiting"), revision: 1 };
    wire([{ type: "done", answered: waiting }]);
    await expect(
      reportQuestionStream(request, new AbortController().signal, () => {}),
    ).resolves.toEqual(waiting);
  });

  it.each([
    [{ type: "failed", message: "Scope changed." }, "Scope changed"],
    [{ type: "done", answered: {} }, "invalid completed answer"],
    [{ type: "progress", snapshot: {} }, "invalid question progress"],
    [{ type: "unknown" }, "unknown answer event"],
  ])("rejects an invalid or failed event without returning an answer", async (event, message) => {
    wire([event]);
    await expect(
      reportQuestionStream(request, new AbortController().signal, () => {}),
    ).rejects.toThrow(String(message));
  });

  it("rejects an unfinished stream, retaining no final answer", async () => {
    wire([{ type: "progress", snapshot }]);
    await expect(
      reportQuestionStream(request, new AbortController().signal, () => {}),
    ).rejects.toThrow("before the answer finished");
  });

  it.each([
    { header: { ...answered.answer.header, pieces: [null] } },
    { steps: [{ ...answered.answer.steps[0], search: { stopped: "done" } }] },
    { pending: { token: "approval", seeds: [], max_tokens: "unbounded" } },
    { annotate: { chats: [{ chat_id: null }] } },
    { plan: { ...answered.answer.plan, alternatives: [null] } },
    { parts: [{ text: "Unverified", citations: [null], figures: [], rung: 0 }] },
  ])("rejects malformed nested fields before rendering or caching", async (invalid) => {
    wire([{ type: "done", answered: { ...answered, answer: { ...answered.answer, ...invalid } } }]);
    await expect(
      reportQuestionStream(request, new AbortController().signal, () => {}),
    ).rejects.toThrow("invalid completed answer");
  });

  it("cancels a held-open request", async () => {
    const source = wire([], false);
    const controller = new AbortController();
    const work = reportQuestionStream(request, controller.signal, () => {});
    controller.abort();
    await expect(work).rejects.toMatchObject({ name: "AbortError" });
    expect(source.cancelled()).toBe(true);
  });

  it("preserves an HTTP refusal", async () => {
    install(() =>
      Promise.resolve(
        new Response(JSON.stringify({ error: { message: "Reopen this report." } }), {
          status: 409,
        }),
      ),
    );
    await expect(
      reportQuestionStream(request, new AbortController().signal, () => {}),
    ).rejects.toThrow("Reopen this report");
  });
});
