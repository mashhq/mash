import { afterEach, describe, expect, it } from "vitest";
import { transport } from "../demo/backend";
import { recordQueue, resetReviews } from "../demo/memory";
import { parseRecord, reviewLine } from "./records";
import { forgetPrompt, offered, pairOffers, ReviewRefused, sendReview } from "./review";
import { parseQueue } from "./reviewQueue";
import type { Answer } from "./routes";
import { install } from "./transport";

const now = Date.UTC(2026, 11, 11, 12);
const queue = () => parseQueue(recordQueue(new URLSearchParams(), now));
const first = () => {
  const entry = queue().items[0]?.records[0];
  if (!entry) throw new Error("the demo queue is empty");
  return entry;
};
afterEach(resetReviews);

describe("a review from the dashboard", () => {
  it("states the memory's revision and the queue's, and takes the memory out", async () => {
    install(transport);
    const before = queue();
    const entry = first();
    await sendReview({ action: "keep", record: entry.record }, "click-1", before.revision);
    const after = queue();
    expect(after.total).toBe(before.total - 1);
    expect(after.revision).not.toBe(before.revision);
    // The page it was sent from is now out of date, and is told so.
    const stale = sendReview(
      { action: "withdraw", record: first().record },
      "click-2",
      before.revision,
    );
    await expect(stale).rejects.toMatchObject({ stale: true });
    expect(queue().total).toBe(after.total);
  });

  it("sends only the typed decision", async () => {
    const sent: unknown[] = [];
    install((path, init) => {
      sent.push([path, init.method, JSON.parse(String(init.body))]);
      return Promise.resolve(new Response("{}", { status: 200 }));
    });
    // The other memory of a pair may be on another machine.
    const [a, b] = [
      first().record,
      { ...first().record, node: "desktop", id: "other", currentRevision: 3 },
    ];
    await sendReview({ action: "holds", record: a, other: b }, "click-3", "rev");
    expect(sent).toEqual([
      [
        "/api/records/review",
        "POST",
        {
          operation_id: "click-3",
          record: { node_id: a.node, id: a.id, revision: a.currentRevision },
          action: "holds",
          related: { node_id: "desktop", id: "other", revision: 3 },
          queue_revision: "rev",
        },
      ],
    ]);
  });

  it("says when Mash did not answer or refused, without sending again", async () => {
    let calls = 0;
    install(() => {
      calls += 1;
      return Promise.reject(new TypeError("offline"));
    });
    const unknown = sendReview({ action: "keep", record: first().record }, "click-4", "rev");
    await expect(unknown).rejects.toBeInstanceOf(ReviewRefused);
    await expect(unknown).rejects.toMatchObject({ stale: false });
    install(() => {
      calls += 1;
      const body = JSON.stringify({ error: { message: "only a candidate can be kept" } });
      return Promise.resolve(new Response(body, { status: 400 }));
    });
    const refused = sendReview({ action: "keep", record: first().record }, "click-5", "rev");
    await expect(refused).rejects.toMatchObject({
      stale: false,
      message: "only a candidate can be kept",
    });
    expect(calls).toBe(2);
  });

  it("offers the reviews Mash named, keeping first, and a pair's only for both", () => {
    const entry = first();
    expect(offered({ ...entry, actions: ["withdraw", "keep"] })).toEqual(["keep", "withdraw"]);
    expect(offered({ ...entry, actions: ["withdraw", "still_holds"] })).toEqual([
      "still_holds",
      "withdraw",
    ]);
    expect(offered({ ...entry, actions: [] })).toEqual([]);
    const side = { ...entry, actions: ["holds", "both_hold"] as const };
    expect(pairOffers([side, side], "holds")).toBe(true);
    expect(pairOffers([side, { ...entry, actions: ["both_hold"] }], "holds")).toBe(false);
    expect(pairOffers([side], "both_hold")).toBe(false);
  });

  it("leaves forgetting to the agent, on the machine that saved the memory", () => {
    const record = { ...first().record, id: "rec_c1", node: "desktop" };
    expect(forgetPrompt(record, "desktop")).toBe("/mash:forget the memory rec_c1");
    expect(forgetPrompt(record, "laptop")).toBe(
      "/mash:forget the memory rec_c1 (saved on desktop: run this there)",
    );
  });

  it("reads a memory's reviews and says each in a line", () => {
    const saved = recordQueue(new URLSearchParams(), now).items[0]?.records[0]?.record;
    if (!saved) throw new Error("the demo queue is empty");
    const row: Answer<"/api/record"> = {
      ...saved,
      reviews: [{ action: "keep", reviewed_at: now, via: "dashboard", reviewer_node: "laptop" }],
    };
    const [review] = parseRecord(row).reviews;
    expect(review && reviewLine(review)).toMatch(/^Kept on .*11.* from the dashboard$/);
  });
});
