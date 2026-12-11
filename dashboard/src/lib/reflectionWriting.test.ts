import { afterEach, describe, expect, it } from "vitest";
import { reflectionDemo } from "../demo/reflection";
import { parseReflection } from "./api";
import { pollEvery, writeReflection, writesItself, writingEnded } from "./reflection";
import type { Period } from "./reflectionPeriod";
import { install } from "./transport";

const period = (start: string): Period => ({
  start,
  end: "2026-12-01T00:00:00.000Z",
  timeZone: "UTC",
  label: "November 2026",
  short: "November",
});
const wire = {
  start: "2026-11-01T00:00:00.000Z",
  end: "2026-12-01T00:00:00.000Z",
  time_zone: "UTC",
};
const unwritten = parseReflection({
  ...reflectionDemo(wire, Date.UTC(2026, 10, 20)),
  writing: null,
});
const written = parseReflection(reflectionDemo(wire, Date.UTC(2026, 11, 9)));

describe("writing a month by itself", () => {
  afterEach(() => install((path, init) => fetch(path, init)));

  it("asks only for an unwritten month with chats, with Mashy set up and nothing under way", () => {
    const month = period("2026-11-01T00:00:00.000Z");
    expect(writesItself(month, unwritten, true)).toBe(true);
    expect(writesItself(month, unwritten, false)).toBe(false);
    expect(writesItself(month, written, true)).toBe(false);
    expect(writesItself(month, { ...written, state: "stale" }, true)).toBe(false);
    const empty = { ...unwritten.context, read: { ...unwritten.context.read, chats: 0 } };
    expect(writesItself(month, { ...unwritten, context: empty }, true)).toBe(false);
    const writing = { state: "writing", started_at: "2026-11-20T00:00:00Z" } as const;
    expect(writesItself(month, { ...unwritten, writing }, true)).toBe(false);
    const failed = { state: "failed", reason: "No credits.", at: "2026-11-20T00:00:00Z" } as const;
    expect(writesItself(month, { ...unwritten, writing: failed }, true)).toBe(false);
  });

  it("asks once for a month however often the page is drawn", async () => {
    const posts: string[] = [];
    const bodies: unknown[] = [];
    install((path, init) => {
      posts.push(`${init.method} ${path}`);
      bodies.push(JSON.parse(String(init.body)));
      return Promise.resolve(
        Response.json({ state: "writing", started_at: "2026-11-20T00:00:00Z" }),
      );
    });
    const month = period("2026-10-31T00:00:00.000Z");
    expect(writesItself(month, unwritten, true)).toBe(true);
    await writeReflection(month, true);
    // The page asked by itself, so the server may give a reply that is no
    // draft one fresh conversation.
    expect(bodies).toEqual([
      { start: month.start, end: month.end, tz: month.timeZone, automatic: true },
    ]);
    // A second view of the month, or the page drawn again, does not ask.
    expect(writesItself(month, unwritten, true)).toBe(false);
    expect(writesItself({ ...month }, unwritten, true)).toBe(false);
    expect(posts).toEqual(["POST /api/insights/reflection/generate"]);
  });

  it("reads again soon while Mashy writes, then less often, and not otherwise", () => {
    const started = Date.parse("2026-11-20T00:00:00Z");
    const writing = { state: "writing", started_at: "2026-11-20T00:00:00Z" } as const;
    expect(pollEvery(writing, started + 5_000)).toBe(2_000);
    expect(pollEvery(writing, started + 60_000)).toBe(5_000);
    expect(pollEvery(writing, started + 600_000)).toBe(15_000);
    expect(pollEvery(null, started)).toBe(false);
    expect(pollEvery({ state: "failed", reason: "x", at: "" }, started)).toBe(false);
  });

  it("reads the month again only once a later answer says the writing ended", () => {
    const writing = { state: "writing", started_at: "2026-11-20T00:00:00Z" } as const;
    const failed = { state: "failed", reason: "x", at: "" } as const;
    const read = { writing, at: 100 };
    expect(writingEnded(read, { writing: null, at: 200 })).toBe(true);
    expect(writingEnded(read, { writing: failed, at: 200 })).toBe(true);
    expect(writingEnded(read, { writing, at: 200 })).toBe(false);
    // An answer from before the month was read, or none yet, says nothing new.
    expect(writingEnded(read, { writing: null, at: 50 })).toBe(false);
    expect(writingEnded(read, { writing: undefined, at: 0 })).toBe(false);
    expect(writingEnded({ writing: null, at: 100 }, { writing: null, at: 200 })).toBe(false);
  });

  it("shows the demo's month in progress being written", () => {
    expect(unwritten.state).toBe("none");
    const demo = parseReflection(reflectionDemo(wire, Date.UTC(2026, 10, 20)));
    expect(demo.writing?.state).toBe("writing");
    expect(written.writing).toBeNull();
    expect(written.writeup?.generated_by.via).toBe("mashy");
  });
});
