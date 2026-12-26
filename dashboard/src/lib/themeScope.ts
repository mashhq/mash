import type { InsightFilters } from "./insightQueries";
import {
  defaultThemeControls,
  parseThemeControls,
  type ThemeControls,
  type ThemePresentation,
} from "./themeControls";
import type { ThemeOptions, ThemeResult, ThemeSelection } from "./themes";
import { addDays, dayOf, dayStart, zoneName } from "./zoneDays";

/**
 * The starting request: the last thirty days, today included, from midnight
 * to midnight in the home time zone, which the analysis also counts its days
 * and timeline bins in. Without a zone it is UTC, as every request from before
 * zones meant, and the request names none.
 */
export function defaultThemeOptions(
  action: "topics" | "clusters" = "topics",
  timeZone = "UTC",
): ThemeOptions {
  const today = dayOf(Date.now(), timeZone);
  return {
    action,
    unit: "chat",
    text: "user",
    selection: {
      start: new Date(dayStart(addDays(today, -29), timeZone)).toISOString(),
      end: new Date(dayStart(addDays(today, 1), timeZone)).toISOString(),
    },
    topic_count: 8,
    group_count: "auto",
    seed: 0,
    ...(timeZone === "UTC" ? {} : { time_zone: timeZone }),
    controls: {
      ...defaultThemeControls(),
      ...(action === "clusters" ? { projection: "umap" as const } : {}),
      qualification: startingThemeQualification({}, timeZone),
    },
  };
}
/** The zone a request counts its days in: the one it names, else UTC. */
export function analysisZone(options: ThemeOptions): string {
  return options.time_zone ?? "UTC";
}
/** How support names its days: "UTC days", or "days in America/New_York time". */
export function supportDays(options: ThemeOptions): string {
  const zone = analysisZone(options);
  return zone === "UTC" ? "UTC days" : `days in ${zoneName(zone)}`;
}
/**
 * Related chats return every chat's place on the map with the groups, which
 * outgrows the default one megabyte at a few hundred chats; five thousand
 * need about five. Limits the reader's own request names are kept.
 */
export function withClusterBudget(options: ThemeOptions): ThemeOptions {
  if (options.action !== "clusters" || options.limits) return options;
  return {
    ...options,
    limits: {
      max_units: 10_000,
      max_text_bytes: 8_000_000,
      timeout_ms: 120_000,
      max_response_bytes: 16_000_000,
    },
  };
}
/** Starting support thresholds; the selection's days are counted in `timeZone`. */
export function startingThemeQualification(
  selection: ThemeSelection,
  timeZone: string,
): ThemeControls["qualification"] {
  const refs = selection.turns ?? selection.chats;
  const chatCount = refs
    ? new Set(refs.map((ref) => JSON.stringify([ref.source_id, ref.chat_id]))).size
    : null;
  if (chatCount === 1)
    return { min_units: 1, min_chats: 1, min_days: 0, min_projects: 0, min_weight: 0.2 };
  const start = Date.parse(selection.start ?? "");
  const end = Date.parse(selection.end ?? "");
  const days =
    Number.isFinite(start) && Number.isFinite(end)
      ? Math.max(1, dayCount(dayOf(start, timeZone), dayOf(end - 1, timeZone)))
      : 2;
  return {
    min_units: 1,
    min_chats: Math.min(3, chatCount || 3),
    min_days: Math.min(2, days),
    min_projects: 1,
    min_weight: 0.2,
  };
}
export function sameThemeOptions(left: ThemeOptions, right: ThemeOptions): boolean {
  const normalize = (options: ThemeOptions) => {
    const controls = parseThemeControls(options.controls);
    if (controls.cluster_algorithm === "auto" && typeof options.group_count === "number")
      controls.cluster_algorithm = "kmeans";
    return [
      options.action,
      options.unit,
      options.text,
      options.inputs ?? "chats",
      options.selection,
      options.topic_count,
      options.group_count,
      options.seed,
      options.sample_size ?? null,
      options.timeline ?? null,
      options.embeddings ?? null,
      options.limits ?? null,
      analysisZone(options),
      controls,
    ];
  };
  return JSON.stringify(normalize(left)) === JSON.stringify(normalize(right));
}
/** What a request covers, its dates as days in the home time zone. */
export function scopeLabel(options: ThemeOptions, timeZone: string): string {
  const selection = options.selection;
  if (selection.turns) return `${selection.turns.length} selected turns`;
  if (selection.chats)
    return selection.chats.length === 1
      ? options.unit === "turn"
        ? "One chat, by turn"
        : "1 selected chat"
      : `${selection.chats.length} selected chats`;
  const format = new Intl.DateTimeFormat(undefined, {
    month: "short",
    day: "numeric",
    timeZone,
  });
  const start = selection.start ? format.format(new Date(selection.start)) : null;
  const end = selection.end ? format.format(new Date(selection.end).getTime() - 1) : null;
  let dates = "All time";
  if (start && end) dates = `${start}–${end}`;
  else if (start) dates = `Since ${start}`;
  else if (end) dates = `Through ${end}`;
  return `${dates} · ${selection.projects?.join(", ") || "All projects"}`;
}
/** A selection from midnight on its first day to midnight after its last, in the home time zone. */
export function filterSelection(
  filters: InsightFilters,
  source: string,
  timeZone: string,
): ThemeSelection {
  const instant = (day: string) => {
    const start = dayStart(day, timeZone);
    return Number.isFinite(start) ? new Date(start).toISOString() : null;
  };
  return {
    start: filters.since ? instant(filters.since) : null,
    end: filters.until && instant(filters.until) ? instant(addDays(filters.until, 1)) : null,
    projects: filters.project ? [filters.project] : null,
    agents: filters.agent ? [filters.agent.startsWith("custom:") ? "custom" : filters.agent] : null,
    ...(filters.agent.startsWith("custom:") ? { exporters: [filters.agent.slice(7)] } : {}),
    sources: source ? [source] : null,
  };
}

/** Calendar days from `first` to `last`, both counted. */
function dayCount(first: string, last: string): number {
  return (Date.parse(last) - Date.parse(first)) / 86_400_000 + 1;
}

function pythonValue(value: unknown): string {
  if (value === null || value === undefined) return "None";
  if (typeof value === "boolean") return value ? "True" : "False";
  if (Array.isArray(value)) return `[${value.map(pythonValue).join(", ")}]`;
  if (typeof value === "object")
    return `{${Object.entries(value)
      .map(([key, item]) => `${JSON.stringify(key)}: ${pythonValue(item)}`)
      .join(", ")}}`;
  return JSON.stringify(value);
}
export function themePython(
  result: ThemeResult,
  presentation?: ThemePresentation,
  clusterLayout: "map" | "groups" = "groups",
): string {
  const request = result.provenance.request;
  const lines = [
    "from mash import insights",
    "",
    "with insights.connect() as session:",
    `    result = session.${result.kind}(`,
    `        unit=${JSON.stringify(request.unit)}, text=${JSON.stringify(request.text)},`,
    `        scope=insights.AnalysisScope.model_validate_json(`,
    `            ${JSON.stringify(JSON.stringify(request.selection))}`,
    "        ),",
    `        seed=${request.seed},`,
    `        sample_size=${request.sample_size ?? "None"},`,
  ];
  if (request.time_zone) lines.push(`        time_zone=${JSON.stringify(request.time_zone)},`);
  if (request.controls) {
    lines.push("        controls=insights.AnalysisControls(");
    const defaults = defaultThemeControls();
    for (const [key, value] of Object.entries(request.controls)) {
      if (JSON.stringify(value) !== JSON.stringify(defaults[key as keyof typeof defaults]))
        lines.push(`            ${key}=${pythonValue(value)},`);
    }
    lines.push("        ),");
  }
  if (request.timeline)
    lines.push(`        timeline=insights.TimelineOptions(**${pythonValue(request.timeline)}),`);
  if (result.kind === "topics")
    lines.push(`        topic_count=${JSON.stringify(request.topic_count)},`);
  else lines.push(`        group_count=${JSON.stringify(request.group_count)},`);
  if (
    result.kind === "clusters" ||
    request.embeddings ||
    request.controls?.topic_algorithm === "bertopic" ||
    request.controls?.focus ||
    request.controls?.categories.length
  )
    lines.push(
      `        embeddings=insights.LocalEmbeddings(device=${JSON.stringify(request.embeddings?.device ?? "auto")}),`,
    );
  if (request.limits)
    lines.push(
      `        limits=insights.AnalysisLimits.model_validate_json(${JSON.stringify(JSON.stringify(request.limits))}),`,
    );
  lines.push("    )");
  if (presentation)
    lines.push(`    display = insights.AnalysisPresentation(**${pythonValue(presentation)})`);
  const display = presentation ? "presentation=display" : "";
  lines.push(
    request.timeline
      ? `    result.project_timeline(${display}).save("project-timeline.html")`
      : result.kind === "topics"
        ? `    result.timeline(${display}).chart(kind="${result.score_kind === "cosine_similarity" ? "line" : "stacked_area"}", x="period", y="${result.score_kind === "mixture" ? "weighted_units" : "matched_units"}", color="label").save("themes.html")`
        : `    result.map(${clusterLayout === "groups" ? `layout="groups"${display ? `, ${display}` : ""}` : display}).chart(kind="scatter", x="x", y="y", color="cluster_id").save("related-chats.html")`,
  );
  if (result.kind === "topics")
    lines.push(
      `    if result.topics:\n        result.wordcloud(result.topics[0].id${presentation ? ", presentation=display" : ""}).save("theme.svg")`,
    );
  return lines.join("\n");
}
