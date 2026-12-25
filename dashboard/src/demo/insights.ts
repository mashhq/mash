import type { SavedReport } from "../lib/insightReports";
import {
  type InsightResult,
  object,
  parseChart,
  parseParameters,
  type Scalar,
  text,
} from "../lib/insights";
import type { Answer } from "../lib/routes";
import { chats, localMachine } from "./history";
import { memoryInsightDemo } from "./memoryInsights";
import { demoActivity, demoHourChats } from "./reflection";
import { chartEvidence, numericalChart, pinnedDefinition } from "./reportCharts";
import { documentDemo, questionDemo } from "./reportDocuments";
import { excerptActivity } from "./reportEvidence";
import { monthReportDemo } from "./reportMonths";
import { storedTopicFixture } from "./storedTopics";
import { themeCatalogFixture, themeDemo, themeSavedFixtures } from "./themes";
import { traceDemo } from "./trace";
import { usageDemo } from "./usage";

const DAY = 86_400_000;
const source = {
  id: "demo",
  node: localMachine,
  revision: 1,
  record_revision: "demo-1",
  schema_version: 62,
  coverage: "complete" as const,
};
const reports = new Map<string, SavedReport>();
let serial = 1;

const insightSchemaFixture: Answer<"/api/insights/schema"> = {
  format_version: 1,
  tables: [
    {
      name: "chats",
      description: "One canonical conversation per source and id.",
      columns: ["source_id", "id", "agent", "title", "project", "started_at"]
        .map((name) => ({
          name,
          type: name === "started_at" ? "TIMESTAMPTZ" : "VARCHAR",
          description: "",
        }))
        .concat({ name: "node", type: "TEXT", description: "" }),
    },
    {
      name: "messages",
      description: "Join conversations on source_id and chat_id.",
      columns: ["source_id", "id", "chat_id", "role", "content", "created_at"]
        .map((name) => ({
          name,
          type: "VARCHAR",
          description: "",
        }))
        .concat([
          { name: "dialogue_characters", type: "BIGINT", description: "" },
          { name: "has_dialogue", type: "BOOLEAN", description: "" },
          { name: "node", type: "TEXT", description: "" },
        ]),
    },
    {
      name: "sources",
      description: "Source revisions and known coverage.",
      columns: ["id", "node", "revision", "coverage"].map((name) => ({
        name,
        type: "VARCHAR",
        description: "",
      })),
    },
  ],
};

export const insightReads = {
  "/api/insights/chats": () => themeCatalogFixture(Date.now()),
  "/api/insights/status": (): Answer<"/api/insights/status"> => ({
    available: true,
    message: "Ragabond Insights is ready.",
  }),
  "/api/insights/schema": () => insightSchemaFixture,
};

export function insightFixture(
  sql: string,
  parameters: Readonly<Record<string, Scalar>>,
  now: number,
  catalogue = chats,
): InsightResult {
  const selected = catalogue.filter((chat) => {
    const time = now - chat.daysAgo * DAY;
    return (
      (!parameters.from || time >= new Date(String(parameters.from)).getTime()) &&
      (!parameters.to || time < new Date(String(parameters.to)).getTime()) &&
      (!parameters.project || chat.project === parameters.project) &&
      (!parameters.agent || chat.agent === parameters.agent) &&
      (!parameters.machine || chat.machine === parameters.machine)
    );
  });
  let names: string[];
  let rows: Scalar[][];
  if (sql.includes("AS weekday")) {
    names = ["weekday", "hour", "prompts"];
    rows =
      catalogue === chats
        ? demoActivity()
        : excerptActivity(selected, now, String(parameters.tz ?? "UTC"));
  } else if (sql.includes("AS hour_prompts")) {
    names = ["chat_id", "node_id", "title", "agent", "hour_prompts"];
    rows =
      catalogue === chats
        ? demoHourChats(Number(parameters.weekday), Number(parameters.hour))
        : excerptActivity(selected, now, String(parameters.tz ?? "UTC"), {
            weekday: Number(parameters.weekday),
            hour: Number(parameters.hour),
          });
  } else if (sql.includes("SELECT c.source_id, c.id AS chat_id")) {
    names = ["source_id", "chat_id", "title", "agent", "project", "node_id"];
    rows = selected.map((chat) => [
      `demo-${chat.machine}`,
      chat.id,
      chat.title,
      chat.agent,
      chat.project,
      chat.machine,
    ]);
  } else if (sql.includes("AS chat_id")) {
    names = ["chat_id", "node_id", "title", "agent", "project", "started_at"];
    rows = selected.map((chat) => [
      chat.id,
      chat.machine,
      chat.title,
      chat.agent,
      chat.project,
      new Date(now - chat.daysAgo * DAY).toISOString(),
    ]);
  } else if (sql.includes("AS instruction") || sql.includes("AS memory_id")) {
    names = sql.includes("AS instruction")
      ? ["instruction", "occurrences", "conversations"]
      : ["memory_id", "question", "recorded_at", "chat_id", "message_id", "node_id"];
    rows = [];
  } else {
    const group = /AS (week|agent|project|machine)/.exec(sql)?.[1] ?? "agent";
    const measure = sql.includes("AS messages") ? "messages" : "conversations";
    const buckets = new Map<string, { label: string; agent: string; value: number }>();
    for (const chat of selected) {
      const date = new Date(now - chat.daysAgo * DAY);
      date.setUTCDate(date.getUTCDate() - ((date.getUTCDay() + 6) % 7));
      const label =
        group === "week"
          ? date.toISOString().slice(0, 10)
          : group === "machine"
            ? chat.machine
            : group === "project"
              ? chat.project
              : chat.agent;
      const key = `${label}:${group === "week" ? chat.agent : ""}`;
      const bucket = buckets.get(key) ?? { label, agent: chat.agent, value: 0 };
      bucket.value += measure === "messages" ? chat.messages.length : 1;
      buckets.set(key, bucket);
    }
    names = group === "week" ? [group, "agent", measure] : [group, measure];
    rows = [...buckets.values()]
      .sort((a, b) => a.label.localeCompare(b.label))
      .map((row) =>
        group === "week" ? [row.label, row.agent, row.value] : [row.label, row.value],
      );
  }
  return {
    columns: names.map((name, index) => ({
      name,
      type: rows.some((row) => typeof row[index] === "number") ? "BIGINT" : "VARCHAR",
    })),
    rows,
    truncated: false,
    warnings: [
      "Sample history. The demo supports the built-in query patterns; run custom SQL in your own Ragabond installation.",
    ],
    visualization: null,
    provenance: {
      source_revision: "demo-history-1",
      sources: [
        ...new Set((catalogue === chats ? chats : selected).map((chat) => chat.machine)),
      ].map((node) => ({
        ...source,
        id: `demo-${node}`,
        node,
      })),
      sql,
      parameters,
      executed_at: new Date(now).toISOString(),
    },
  };
}

export function insightDemo(
  path: string,
  body: unknown,
  now: number,
): { status: number; body: unknown } {
  try {
    if (path === "/api/insights/topics")
      return { status: 200, body: storedTopicFixture(body, now) };
    const request = object(body);
    const month = monthReportDemo(path, request, now);
    if (month) return month;
    const asked = questionDemo(path, request);
    if (asked) return asked;
    const document = documentDemo(
      path,
      request,
      now,
      (id, revision) => {
        const saved =
          reports.get(id) ?? themeSavedFixtures().find((item) => object(item).id === id);
        if (!saved || object(saved).revision !== revision)
          throw new Error("This saved chart changed. Choose it again.");
        return pinnedDefinition(saved);
      },
      (page, section) => {
        const chart = section.definition;
        if (chart.analysis) return numericalChart(page, chart, now);
        const parameters = {
          ...chart.parameters,
          from: page.prepared.period.start,
          to: page.prepared.period.end,
          tz: page.prepared.period.time_zone,
        };
        const result = insightFixture(
          chart.sql ?? "",
          parameters,
          now,
          chartEvidence(page, chart, now),
        );
        return { ...result, visualization: chart.chart ?? null };
      },
    );
    if (document) return document;
    const themes = themeDemo(path, request, now);
    if (themes) return themes;
    if (path === "/api/insights/builder/query") {
      const started = performance.now();
      const result = usageDemo(request.request, now);
      if (!result) throw new Error("This demo supports the six built-in Usage builder requests.");
      return {
        status: 200,
        body: {
          version: 1,
          result,
          timing_ms: { queue: 0, database: 0, total: performance.now() - started },
          advice: [
            {
              code: "demo_timing",
              message: "Demo timing measures in-browser fixture preparation.",
            },
          ],
        },
      };
    }
    if (path === "/api/insights/query") {
      const trace = traceDemo(request, now);
      if (trace) return { status: 200, body: trace };
      const sql = text(request.sql);
      const memory = memoryInsightDemo(sql, now);
      if (memory) return { status: 200, body: memory };
      if (
        !/\bFROM (chats|messages|memories)\b/i.test(sql) ||
        /\b(drop|delete|update|insert|attach|copy)\b/i.test(sql)
      )
        throw new Error(
          "This demo supports its built-in read-only query patterns. Try the visual query builder.",
        );
      const result = insightFixture(sql, parseParameters(request.parameters), now);
      return { status: 200, body: { ...result, visualization: parseChart(request.chart) } };
    }
    if (path !== "/api/insights/reports")
      throw new Error("This analysis is unavailable in the demo.");
    const action = text(request.action);
    if (action === "list")
      return {
        status: 200,
        body: { reports: [...reports.values(), ...themeSavedFixtures()], deleted: null },
      };
    const id = typeof request.id === "string" ? request.id : "";
    const existing = reports.get(id);
    if (action === "get")
      return { status: 200, body: { reports: existing ? [existing] : [], deleted: null } };
    if (id && (!existing || existing.revision !== request.expected_revision))
      throw new Error("This report changed. Reopen it before trying again.");
    if (action === "delete") {
      reports.delete(id);
      return { status: 200, body: { reports: [], deleted: id } };
    }
    if (action === "refresh" && existing) {
      const result = insightFixture(existing.definition.sql, existing.definition.parameters, now);
      const next = {
        ...existing,
        result: { ...result, visualization: existing.definition.chart },
        needs_refresh: false,
        revision: existing.revision + 1,
      };
      reports.set(id, next);
      return { status: 200, body: { reports: [next], deleted: null } };
    }
    const definition =
      action === "duplicate" && existing
        ? { ...existing.definition, name: text(request.name) }
        : request.definition;
    const next = {
      id: action === "duplicate" || !id ? String(serial++).padStart(32, "0") : id,
      revision: (existing?.revision ?? 0) + 1,
      created_at: new Date(now).toISOString(),
      updated_at: new Date(now).toISOString(),
      definition,
      result: null,
      needs_refresh: true,
    };
    // The production parser checks fixtures at the same boundary as real responses.
    return { status: 200, body: { reports: [store(next)], deleted: null } };
  } catch (error) {
    return {
      status: 400,
      body: {
        error: { message: error instanceof Error ? error.message : "Invalid demo request." },
      },
    };
  }
}

import { parseReport } from "../lib/insightReports";

function store(value: unknown): SavedReport {
  const report = parseReport(value);
  reports.set(report.id, report);
  return report;
}
