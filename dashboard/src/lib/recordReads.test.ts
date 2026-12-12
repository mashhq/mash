import { describe, expect, it } from "vitest";
import {
  parseReads,
  type RecordReads,
  readsLine,
  recalledHow,
  recalledLine,
  recalledSince,
} from "./recordReads";

const day = (instant: number): string => new Date(instant).toISOString().slice(0, 10);
const reads = (patch: Partial<RecordReads> = {}): RecordReads => ({
  asked: 0,
  injected: 0,
  lastAskedAt: null,
  agents: [],
  recording: true,
  since: Date.parse("2026-12-11T08:00:00Z"),
  ...patch,
});

describe("a record's reads", () => {
  it("says how often it was asked for, when last and by which agents", () => {
    const line = readsLine(
      reads({
        asked: 14,
        injected: 30,
        lastAskedAt: Date.parse("2026-12-19T10:00:00Z"),
        agents: ["claude-code", "codex", "some-client"],
      }),
      day,
    );
    expect(line).toEqual({
      state: "asked",
      text: "Asked for 14 times, last on 2026-12-19, by Claude Code, Codex and some-client. Mash's plugin showed it to an agent unasked 30 times.",
    });
    expect(readsLine(reads({ asked: 1, agents: ["codex"] }), day).text).toBe(
      "Asked for 1 time, by Codex.",
    );
  });

  it("says since when a record was never asked for", () => {
    expect(readsLine(reads(), day)).toEqual({
      state: "never",
      text: "Never asked for since 2026-12-11, the oldest read the usage log holds.",
    });
    expect(readsLine(reads({ injected: 1 }), day).text).toContain("unasked 1 time.");
  });

  it("tells no log apart from no reads", () => {
    const off = readsLine(reads({ recording: false, since: null }), day);
    expect(off.state).toBe("unknown");
    expect(off.text).toContain("not keeping a usage log");
    // A log that is on and empty cannot say "never" either.
    const empty = readsLine(reads({ since: null }), day);
    expect(empty).toEqual({
      state: "unknown",
      text: "Not asked for yet: the usage log holds no read so far.",
    });
    // A log turned off after it counted keeps what it counted.
    expect(readsLine(reads({ recording: false, asked: 2 }), day).text).toBe(
      "Asked for 2 times. The usage log is off now, so nothing newer is counted.",
    );
  });

  it("reads a service that does not say whether it keeps a log", () => {
    const wire = {
      asked: 3,
      injected: 0,
      agents: ["codex"],
      last_asked_at: null,
      last_injected_at: null,
    };
    expect(parseReads(wire)).toEqual({
      asked: 3,
      injected: 0,
      lastAskedAt: null,
      agents: ["codex"],
      recording: null,
      since: null,
    });
  });
});

describe("a memory recalled in a chat", () => {
  it("tells given at the start from asked for, and both", () => {
    expect(recalledLine(reads({ injected: 1 }))).toBe("Given at the start");
    expect(recalledLine(reads({ asked: 1 }))).toBe("Asked for");
    expect(recalledLine(reads({ asked: 3 }))).toBe("Asked for 3 times");
    expect(recalledLine(reads({ asked: 2, injected: 1 }))).toBe(
      "Given at the start, then asked for 2 times",
    );
    expect(recalledHow(reads({ asked: 1, injected: 2 }))).toBe("both");
  });

  it("says since when the log holds reads only when it began after the chat", () => {
    const since = Date.parse("2026-12-11T08:00:00Z");
    expect(recalledSince(reads(), since - 1)).toBe(since);
    expect(recalledSince(reads(), since + 1)).toBeNull();
    expect(recalledSince(reads(), undefined)).toBe(since);
    expect(recalledSince(reads({ since: null }), undefined)).toBeNull();
  });
});
