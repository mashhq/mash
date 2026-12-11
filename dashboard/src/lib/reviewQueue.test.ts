import { describe, expect, it } from "vitest";
import { respond } from "../demo/backend";
import { parseQueue, type Reason, reasons, reviewPrompt, sections, wording } from "./reviewQueue";
import type { Answer } from "./routes";

type Answered = Answer<"/api/records/queue">;
const demo = respond("/api/records/queue", "GET", Date.UTC(2026, 10, 20)).body as Answered;
const first = demo.items[0];
if (!first) throw new Error("the demo queue is empty");
const entry = first.records[0];
if (!entry) throw new Error("the demo item has no record");
const on = (node: string, id: string) => ({
  ...entry,
  record: { ...entry.record, node_id: node, id },
});
const item = (reason: Reason, ...records: Answered["items"][number]["records"]) => ({
  reason,
  since: 1,
  records,
});

describe("the review queue", () => {
  it("reads the demo's queue and its count, which carries no records", () => {
    const queue = parseQueue(demo);
    expect(queue.total).toBe(queue.items.length);
    expect(queue.items.every((each) => each.reason === "unconfirmed")).toBe(true);
    expect(queue.items[0]?.records[0]?.agent).not.toBeNull();
    const count = respond("/api/records/queue?count=true", "GET", 0).body as Answered;
    expect(count).toMatchObject({ items: [], total: queue.total });
  });

  it("refuses an item without a record or without its current revision", () => {
    expect(() => parseQueue({ ...demo, items: [item("conflict")] })).toThrow(
      /invalid review queue/,
    );
    const lost = { ...entry, record: { ...entry.record, current_revision: 7 } };
    expect(() => parseQueue({ ...demo, items: [item("unconfirmed", lost)] })).toThrow(
      /invalid review queue/,
    );
  });

  it("groups items by reason in queue order and words every reason", () => {
    const queue = parseQueue({
      ...demo,
      items: [
        item("unasked_90_days", on("laptop", "d")),
        item("source_changed", on("laptop", "c")),
        item("conflict", on("laptop", "a"), on("laptop", "b")),
        item("source_changed", on("laptop", "e")),
      ],
    });
    expect(sections(queue.items).map((each) => [each.reason, each.items.length])).toEqual([
      ["conflict", 1],
      ["source_changed", 2],
      ["unasked_90_days", 1],
    ]);
    expect(Object.keys(wording).sort()).toEqual([...reasons].sort());
  });

  it("copies a prompt naming the records, why they wait, and another machine to run on", () => {
    const queue = parseQueue({
      ...demo,
      items: [
        item("conflict", on("laptop", "rec_a3"), on("laptop", "rec_b7")),
        item("source_changed", on("desktop", "rec_c1")),
      ],
    });
    const [conflict, changed] = queue.items;
    if (!conflict || !changed) throw new Error("two items expected");
    expect(reviewPrompt(conflict, "laptop")).toBe(
      "/mash:review-memory rec_a3 rec_b7 (conflict: keep one)",
    );
    expect(reviewPrompt(changed, "laptop")).toBe(
      "/mash:review-memory rec_c1 (source changed: cite it again, or withdraw; saved on desktop: run this there)",
    );
    // Without knowing this machine, no other machine is named.
    expect(reviewPrompt(changed, "")).not.toContain("run this there");
  });
});
