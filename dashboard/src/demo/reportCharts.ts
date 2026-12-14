import { parseReport } from "../lib/insightReports";
import { parseHistorySelection } from "../lib/insightScope";
import { object, parseChart, parseParameters, text } from "../lib/insights";
import type { ReportPage } from "../lib/reportDocuments";
import type { Wire } from "../lib/routes";
import { parseThemePresentation } from "../lib/themeControls";
import { parseThemeOptions } from "../lib/themes";
import { demoDate } from "./reflection";
import { evidence } from "./reportEvidence";
import { themeFixture } from "./themes";

/** Existing demo chart parsers validate the stored wire fields. Cloning removes
 * their readonly view before handing the definition to the mutable wire model. */
export function pinnedDefinition(value: unknown): Wire["Definition"] {
  const saved = object(value),
    raw = object(saved.definition);
  const presentation = parseThemePresentation(raw.analysis_presentation);
  if (raw.analysis == null) {
    const parsed = parseReport(value).definition;
    return structuredClone({
      ...parsed,
      nodes: parsed.nodes ?? null,
      analysis: null,
      analysis_presentation: presentation,
    }) as Wire["Definition"];
  }
  const analysis = parseThemeOptions(raw.analysis);
  if (raw.refresh !== "manual" && raw.refresh !== "on_open")
    throw new Error("Choose a chart refresh setting.");
  if (typeof raw.show_legend !== "boolean") throw new Error("Choose a chart legend setting.");
  return structuredClone({
    name: text(raw.name),
    collection: text(raw.collection),
    time_zone: text(raw.time_zone),
    sql: null,
    nodes: raw.nodes == null ? null : strings(raw.nodes),
    parameters: parseParameters(raw.parameters ?? {}),
    chart: parseChart(raw.chart ?? null),
    selection: raw.selection == null ? null : parseHistorySelection(raw.selection),
    period: null,
    refresh: raw.refresh,
    show_legend: raw.show_legend,
    analysis,
    analysis_presentation: presentation,
  }) as Wire["Definition"];
}

function strings(value: unknown): string[] {
  if (!Array.isArray(value)) throw new Error("Choose chart scope values.");
  return value.map(text);
}
function intersect<T extends string>(
  left: T[] | null | undefined,
  right: T[] | null | undefined,
): T[] | null {
  if (!right) return left ?? null;
  const result = left ? left.filter((value) => right.includes(value)) : right;
  if (!result.length) throw new Error("This chart and report have no shared scope.");
  return result;
}

export function chartEvidence(page: ReportPage, chart: Wire["Definition"], now: number) {
  const report = page.prepared.report.definition;
  const selection = chart.analysis?.selection ?? chart.selection;
  const scope = {
    nodes: intersect(report.scope.nodes, chart.nodes),
    projects: intersect(report.scope.projects, selection?.projects),
    agents: intersect(report.scope.agents, selection?.agents),
    exporters: intersect(report.scope.exporters, selection?.exporters),
    sources: intersect(report.scope.sources, selection?.sources),
    exclude_subagents: report.scope.exclude_subagents || (selection?.exclude_subagents ?? false),
  };
  const found = evidence({ ...report, scope }, page.prepared.period, now);
  const selected = found.selected.filter(
    (chat) =>
      (!selection?.chats ||
        selection.chats.some(
          (ref) => ref.chat_id === chat.id && ref.source_id === `demo-${chat.machine}`,
        )) &&
      (!selection?.turns ||
        selection.turns.some(
          (ref) => ref.chat_id === chat.id && ref.source_id === `demo-${chat.machine}`,
        )),
  );
  const start = Date.parse(page.prepared.period.start),
    end = Date.parse(page.prepared.period.end);
  // The SQL fixture dates must match the same monthly fiction as the report.
  return selected.map((chat) => ({
    ...chat,
    daysAgo:
      (now - demoDate(chat, now, report.period.mode === "month" ? { start, end } : null)) /
      86400000,
  }));
}

export function numericalChart(page: ReportPage, chart: Wire["Definition"], now: number) {
  const selected = chartEvidence(page, chart, now);
  const options = parseThemeOptions(chart.analysis);
  return themeFixture(
    {
      ...options,
      time_zone: page.prepared.period.time_zone,
      selection: {
        ...options.selection,
        start: null,
        end: null,
        chats: selected.map((chat) => ({ source_id: `demo-${chat.machine}`, chat_id: chat.id })),
      },
    },
    now,
  );
}
