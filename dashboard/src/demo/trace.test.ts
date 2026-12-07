import { describe, expect, it } from "vitest";
import { parseCatalog, parseMessages } from "../lib/api";
import { parseResult } from "../lib/insights";
import { spawnedBy } from "../lib/subagents";
import { buildTrace, timeShares } from "../lib/trace";
import { parseCalls, parseTurns, traceQueries } from "../lib/traceQueries";
import { respond } from "./backend";
import { chats } from "./history";
import { insightDemo } from "./insights";

const now = Date.UTC(2026, 10, 12);
/** The trace as the page reads it: the two reads, through the real parsers. */
function trace(id: string, machine: string) {
  const queries = traceQueries(id, machine);
  const read = (query: unknown) => {
    const answer = insightDemo("/api/insights/query", JSON.parse(JSON.stringify(query)), now);
    expect(answer.status).toBe(200);
    return parseResult(JSON.parse(JSON.stringify(answer.body)));
  };
  return buildTrace(parseTurns(read(queries.turns)), parseCalls(read(queries.calls)));
}

describe("the demo's traces", () => {
  it("answers every chat's trace with rows the transcript can be opened at", () => {
    for (const chat of chats) {
      const built = trace(chat.id, chat.machine);
      const page = parseMessages(
        respond(`/api/chat?id=${chat.id}&limit=500`, "GET", now).body as never,
      );
      const ids = new Set(page.messages.map((message) => message.id));
      expect(built.turns.length, chat.id).toBeGreaterThan(0);
      for (const turn of built.turns) {
        expect(ids.has(turn.messageId ?? ""), `${chat.id} turn`).toBe(true);
        for (const call of turn.calls)
          expect(ids.has(call.messageId), `${chat.id} call`).toBe(true);
      }
      expect(built.totals.calls).toBe(chat.messages.filter((message) => message.call).length);
    }
  });

  it("shows a loop, measured, estimated and unknown calls and both subagent hand-offs in the release chat", () => {
    const built = trace("release-0-2", "laptop");
    const [turn] = built.turns;
    expect(
      turn?.rows.map((row) =>
        row.kind === "loop" ? `${row.name}×${row.calls.length}` : row.call.name,
      ),
    ).toEqual(["Agent", "Agent", "Read", "Bash×3", "Edit", "Bash"]);
    // The commands are measured, the edit has nothing, the rest is estimated.
    expect(built.totals).toMatchObject({ calls: 8, estimated: 3, unknown: 1 });
    expect(
      turn?.calls.filter((call) => call.estimatedMs !== undefined).map((call) => call.name),
    ).toEqual(["Agent", "Agent", "Read"]);
    const shares = timeShares(built.totals);
    expect(shares?.accounted).toBeGreaterThan(0);
    expect(shares?.estimatedShare).toBeGreaterThan(0);
    expect((shares?.accounted ?? 1) + (shares?.estimatedShare ?? 1)).toBeLessThan(1);
    const catalog = parseCatalog(respond("/api/chats", "GET", now).body as never);
    const children = catalog.all.filter((chat) => chat.subagent?.parentId === "release-0-2");
    const started = turn?.calls.flatMap((call) => spawnedBy(children, call.callId)?.id ?? []);
    expect(started).toEqual(["release-windows-tests", "release-notes"]);
  });

  it("marks where a chat branched and leaves untimed agents unmeasured", () => {
    expect(trace("sign-in-tokens", "laptop").turns.map((turn) => turn.boundary)).toEqual([
      "start",
      "user_reply",
      "branch",
    ]);
    const untimed = trace("staging-database-costs", "build-box");
    expect(untimed.totals).toMatchObject({
      calls: 1,
      estimated: 0,
      unknown: 1,
      toolMs: 0,
      estimatedMs: 0,
    });
  });

  it("answers nothing for a chat on another machine", () => {
    expect(trace("release-0-2", "workstation").turns).toEqual([]);
  });
});
