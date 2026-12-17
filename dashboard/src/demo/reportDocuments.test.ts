import { describe, expect, it } from "vitest";
import { providerOf } from "../lib/agents";
import { list, object, parseResult } from "../lib/insights";
import { chats } from "./history";
import { insightDemo } from "./insights";
import { resolve } from "./reportDefinitions";
import { monthlyPage } from "./reportMonths";

const now = Date.UTC(2026, 11, 14);
const base = monthlyPage({ month: "2026-11-01", time_zone: "America/New_York" }, now).prepared
  .report.definition;
const call = (path: string, body: unknown) => insightDemo(`/api/insights/${path}`, body, now);
function save(definition: unknown, extra = {}) {
  const response = call("documents", { action: "save", definition, ...extra });
  expect(response.status, JSON.stringify(response.body)).toBe(200);
  return object(list(object(response.body).reports)[0]);
}
function read(report: Record<string, unknown>) {
  const response = call("documents/read", { id: report.id, expected_revision: report.revision });
  expect(response.status).toBe(200);
  return object(response.body);
}

describe("saved demo reports", () => {
  it("keeps prose and scope when editing presentation, and rejects stale writes", () => {
    const first = save(base);
    const before = read(first);
    const edited = save(
      { ...base, name: "My review", sections: [...base.sections].reverse() },
      { id: first.id, expected_revision: first.revision },
    );
    const after = read(edited);
    expect(object(after.prepared).scope_key).toBe(object(before.prepared).scope_key);
    expect(list(object(after.data).sections).map((value) => object(value).id)).toEqual(
      list(object(before.data).sections)
        .map((value) => object(value).id)
        .reverse(),
    );
    expect(list(object(after.data).sections).filter((value) => object(value).result)).toHaveLength(
      9,
    );
    expect(
      call("documents", { action: "delete", id: first.id, expected_revision: first.revision })
        .status,
    ).toBe(400);
    const copied = call("documents", {
      action: "duplicate",
      id: edited.id,
      expected_revision: edited.revision,
      name: "Copy",
    });
    expect(copied.status).toBe(200);
    expect(object(list(object(copied.body).reports)[0]).id).not.toBe(first.id);
    expect(
      call("documents", { action: "delete", id: edited.id, expected_revision: edited.revision })
        .status,
    ).toBe(200);
    expect(
      call("documents/read", { id: edited.id, expected_revision: edited.revision }).status,
    ).toBe(400);
  });

  it("intersects scope filters and never attaches whole-month prose to a subset", () => {
    const chosen = chats.find((chat) => !chat.subagent);
    if (!chosen) throw new Error("Missing demo chat");
    const scope = {
      ...base.scope,
      projects: [chosen.project],
      nodes: [chosen.machine],
      sources: [`demo-${chosen.machine}`],
      agents: [providerOf(chosen.agent)],
    };
    const page = read(save({ ...base, scope }));
    const data = object(page.data),
      context = object(data.context);
    const expected = chats.filter(
      (chat) =>
        !chat.subagent &&
        chat.project === chosen.project &&
        chat.machine === chosen.machine &&
        providerOf(chat.agent) === providerOf(chosen.agent),
    );
    expect(list(context.chats).map((chat) => object(object(chat).ref).chat_id)).toEqual(
      expected.map((chat) => chat.id),
    );
    expect(object(context.numbers).prompts).toBe(
      expected.reduce(
        (sum, chat) => sum + chat.messages.filter((message) => message.role === "user").length,
        0,
      ),
    );
    expect(list(data.sections).every((section) => object(section).result === null)).toBe(true);
    expect(context.memory).toBeNull();
    const empty = read(save({ ...base, scope: { ...scope, exporters: ["not-in-demo"] } }));
    expect(object(object(empty.data).context).chats).toEqual([]);
  });

  it("resolves inclusive fixed dates and rolling days across daylight saving", () => {
    expect(
      resolve(
        { ...base, period: { mode: "fixed", start: "2026-11-01", through: "2026-11-01" } },
        now,
      ),
    ).toEqual({
      start: "2026-11-01T04:00:00.000Z",
      end: "2026-11-02T05:00:00.000Z",
      time_zone: base.time_zone,
    });
    expect(
      resolve({ ...base, period: { mode: "rolling", days: 2 } }, Date.UTC(2026, 10, 2, 12)),
    ).toEqual({
      start: "2026-11-01T04:00:00.000Z",
      end: "2026-11-03T05:00:00.000Z",
      time_zone: base.time_zone,
    });
  });

  it("pins chart definitions and narrows their rows to the report's scope", () => {
    const chosen = chats.find((chat) => !chat.subagent);
    if (!chosen) throw new Error("Missing demo chat");
    const definition = {
      name: "Chat evidence",
      collection: "",
      sql: "SELECT c.source_id, c.id AS chat_id FROM chats c",
      parameters: {},
      period: null,
      time_zone: "UTC",
      chart: null,
      show_legend: true,
      refresh: "manual",
      nodes: [chosen.machine],
    };
    const response = call("reports", { action: "save", definition });
    expect(response.status).toBe(200);
    const chart = object(list(object(response.body).reports)[0]);
    const report = save({
      ...base,
      scope: { ...base.scope, projects: [chosen.project] },
      sections: [
        ...base.sections,
        {
          id: "evidence",
          type: "chart",
          enabled: true,
          width: "wide",
          chart_id: chart.id,
          chart_revision: chart.revision,
          definition: { sql: "forged" },
        },
      ],
    });
    const page = read(report),
      prepared = object(page.prepared),
      context = object(object(page.data).context);
    const request = {
      id: report.id,
      expected_revision: report.revision,
      expected_scope_key: prepared.scope_key,
      expected_source_revision: context.source_revision,
      section_id: "evidence",
    };
    const result = parseResult(call("documents/chart", request).body);
    expect(result.rows.map((row) => row[1])).toEqual(
      chats
        .filter(
          (chat) =>
            !chat.subagent && chat.project === chosen.project && chat.machine === chosen.machine,
        )
        .map((chat) => chat.id),
    );
    expect(
      call("reports", { action: "delete", id: chart.id, expected_revision: chart.revision }).status,
    ).toBe(200);
    const edited = save(report.definition, { id: report.id, expected_revision: report.revision });
    expect(
      call("documents/chart", { ...request, expected_revision: edited.revision }).body,
    ).toEqual(result);
    expect(call("documents/generate", request).status).toBe(400);
  });
});

describe("a demo report's own question", () => {
  it("answers on consent, keeps the plan once, and re-asks by another reading", () => {
    const report = save({
      ...base,
      sections: [
        ...base.sections,
        {
          type: "question",
          id: "q1",
          question: "Where did I get stuck?",
          period: "all_history",
          enabled: true,
          width: "wide",
        },
      ],
    });
    const page = read(report);
    const scope_key = object(page.prepared).scope_key;
    const ask = (revision: unknown, extra: Record<string, unknown> = {}) =>
      call("documents/question", {
        id: report.id,
        expected_revision: revision,
        expected_scope_key: scope_key,
        section_id: "q1",
        consent: true,
        approved: null,
        alternative: null,
        ...extra,
      });
    expect(ask(report.revision, { consent: false }).status).toBe(400);
    expect(ask(report.revision, { alternative: 0 }).status).toBe(400);
    const first = object(ask(report.revision).body);
    expect(first.revision).toBe(Number(report.revision) + 1);
    expect(list(object(first.answer).parts).length).toBeGreaterThan(0);
    expect(object(object(first.answer).scope)).toMatchObject({ start: null, end: null });
    const again = object(ask(first.revision).body);
    expect(again.revision).toBe(first.revision);
    expect(object(object(again.answer).header).saved).toBeTruthy();
    const other = object(object(ask(first.revision, { alternative: 0 }).body).answer);
    expect(object(other.pending).token).toBe("demo-approval");
    const definition = object(read({ id: report.id, revision: first.revision }).prepared);
    const sections = list(object(object(definition.report).definition).sections).map(object);
    expect(sections.find((section) => section.id === "q1")?.plan).toBeTruthy();
    expect(sections.find((section) => section.id === "q1")?.period).toBe("all_history");
  });

  it("saves, lists and deletes questions, as methods", () => {
    const plan = { interpretation: "Friction, grouped", steps: [] };
    const kept = object(call("questions/save", { question: "Where did I get stuck?", plan }).body);
    expect(list(object(call("questions/saved", { action: "list" }).body).questions)).toHaveLength(
      1,
    );
    call("questions/saved", { action: "delete", id: kept.id });
    expect(list(object(call("questions/saved", { action: "list" }).body).questions)).toHaveLength(
      0,
    );
  });
});
