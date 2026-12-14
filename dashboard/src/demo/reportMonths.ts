// Monthly report transport for the fictional demo; never calls a model.
import { object, text } from "../lib/insights";
import { monthThemes } from "../lib/reflectionCharts";
import type { ReportPage } from "../lib/reportDocuments";
import { dayStart, zoneMidnight } from "../lib/zoneDays";
import { demoActivity, demoHourChats, reflectionContext } from "./reflection";
import { reflectionWriteup } from "./reflectionWriteup";
import { activityRows } from "./reportEvidence";
import { reportPage } from "./reportPage";
import { themeFixture } from "./themes";

export function monthlyPage(value: unknown, now: number): ReportPage {
  const preset = object(value);
  const month = text(preset.month);
  const timeZone = text(preset.time_zone);
  const start = dayStart(month, timeZone);
  if (!Number.isFinite(start) || !month.endsWith("-01"))
    throw new Error("Choose the first day of a calendar month.");
  const end = zoneMidnight(Number(month.slice(0, 4)), Number(month.slice(5, 7)), 1, timeZone);
  const period = {
    start: new Date(start).toISOString(),
    end: new Date(end).toISOString(),
    time_zone: timeZone,
  };
  return reportPage(reflectionContext(period), end <= now ? reflectionWriteup(period) : null, {
    month,
    time_zone: timeZone,
  });
}

function identity(request: Record<string, unknown>, now: number): ReportPage {
  const page = monthlyPage(request.preset, now);
  const { report, scope_key } = page.prepared;
  if (
    request.id !== report.id ||
    request.expected_revision !== report.revision ||
    request.expected_scope_key !== scope_key
  )
    throw new Error("This report changed. Reopen it before trying again.");
  return page;
}

function section(page: ReportPage, id: unknown) {
  const section = page.prepared.report.definition.sections.find(
    (section) => section.id === id && section.enabled,
  );
  if (section?.type !== "builtin") throw new Error("Choose an enabled report section.");
  return section;
}

function activity(page: ReportPage, hourValue: unknown, now: number, example: boolean) {
  let names: string[];
  let rows: (string | number)[][];
  if (hourValue == null) {
    names = ["weekday", "hour", "prompts"];
    rows = example ? demoActivity() : activityRows(page.data.context);
  } else {
    const hour = object(hourValue);
    if (
      typeof hour.weekday !== "number" ||
      !Number.isInteger(hour.weekday) ||
      hour.weekday < 1 ||
      hour.weekday > 7 ||
      typeof hour.hour !== "number" ||
      !Number.isInteger(hour.hour) ||
      hour.hour < 0 ||
      hour.hour > 23
    )
      throw new Error("Choose a weekday and hour from the activity chart.");
    names = ["chat_id", "node_id", "title", "agent", "hour_prompts"];
    rows = example
      ? demoHourChats(hour.weekday, hour.hour)
      : activityRows(page.data.context, { weekday: hour.weekday, hour: hour.hour });
  }
  return {
    columns: names.map((name) => ({ name, type: "text" })),
    rows,
    truncated: false,
    warnings: ["Illustrative activity from fictional demo history."],
    visualization: null,
    provenance: {
      source_revision: page.data.context.source_revision,
      sources: page.data.context.coverage.sources,
      sql: "",
      parameters: {},
      executed_at: new Date(now).toISOString(),
      scope: {
        start: Date.parse(page.prepared.period.start),
        end: Date.parse(page.prepared.period.end),
      },
      excluded_undated_messages: 0,
    },
  };
}

export function monthReportDemo(path: string, request: Record<string, unknown>, now: number) {
  if (path === "/api/insights/documents/month")
    return { status: 200, body: monthlyPage(request, now) };
  if (path === "/api/insights/documents/month/writing") {
    monthlyPage(request, now);
    return { status: 200, body: { state: "idle" } };
  }
  if (
    path === "/api/insights/documents/month/generate" ||
    path === "/api/insights/documents/generate"
  )
    return {
      status: 400,
      body: {
        error: {
          message: "The demo has no model service. Generate reports in your own Mash installation.",
        },
      },
    };
  if (request.preset == null) return null;
  if (path !== "/api/insights/documents/chart" && path !== "/api/insights/documents/writing")
    return null;
  const page = identity(request, now);
  section(page, request.section_id);
  if (path.endsWith("/writing")) return { status: 200, body: { state: "idle" } };
  return builtinChart(page, request, now, true);
}

export function builtinChart(
  page: ReportPage,
  request: Record<string, unknown>,
  now: number,
  example: boolean,
) {
  const chosen = section(page, request.section_id);
  if (request.expected_source_revision !== page.data.context.source_revision)
    throw new Error("This report's evidence changed. Refresh it before reading charts.");
  if (chosen.kind === "activity")
    return { status: 200, body: activity(page, request.hour, now, example) };
  if (chosen.kind !== "chat_map" || request.hour != null) throw new Error("Choose a report chart.");
  const period = page.prepared.period;
  const options = monthThemes(
    { start: period.start, end: period.end, timeZone: period.time_zone, label: "", short: "" },
    null,
  );
  // The monthly fiction places these chats in the selected month in every zone.
  // Explicit references keep the map on exactly the report's chat set.
  return {
    status: 200,
    body: themeFixture(
      { ...options, selection: { chats: page.data.context.chats.map((chat) => chat.ref) } },
      now,
    ),
  };
}
