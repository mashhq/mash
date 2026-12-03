import type { InsightFilters } from "./insightQueries";
import type { ThemeOptions, ThemeResult, ThemeSelection } from "./themes";

export function defaultThemeOptions(): ThemeOptions {
  const end = new Date();
  end.setUTCHours(0, 0, 0, 0);
  end.setUTCDate(end.getUTCDate() + 1);
  const start = new Date(end);
  start.setUTCDate(start.getUTCDate() - 30);
  return {
    action: "topics",
    unit: "chat",
    text: "user",
    selection: { start: start.toISOString(), end: end.toISOString() },
    topic_count: 8,
    group_count: "auto",
    seed: 0,
  };
}
export function scopeLabel(options: ThemeOptions): string {
  const selection = options.selection;
  if (selection.turns) return `${selection.turns.length} selected turns`;
  if (selection.chats)
    return selection.chats.length === 1
      ? options.unit === "turn"
        ? "One chat, by turn"
        : "1 selected chat"
      : `${selection.chats.length} selected chats`;
  const dates =
    selection.start && selection.end
      ? `${new Date(selection.start).toLocaleDateString(undefined, { month: "short", day: "numeric", timeZone: "UTC" })}–${new Date(new Date(selection.end).getTime() - 1).toLocaleDateString(undefined, { month: "short", day: "numeric", timeZone: "UTC" })}`
      : "All time";
  return `${dates} · ${selection.projects?.join(", ") || "All projects"}`;
}
export function filterSelection(filters: InsightFilters, source: string): ThemeSelection {
  const end = filters.until ? new Date(`${filters.until}T00:00:00Z`) : null;
  end?.setUTCDate(end.getUTCDate() + 1);
  return {
    start: filters.since ? `${filters.since}T00:00:00Z` : null,
    end: end?.toISOString() ?? null,
    projects: filters.project ? [filters.project] : null,
    agents: filters.agent ? [filters.agent] : null,
    sources: source ? [source] : null,
  };
}

export function themePython(result: ThemeResult, shared: boolean): string {
  const request = result.provenance.request;
  const lines = [
    "from mash import insights",
    "",
    `with insights.connect(${shared ? "shared=True" : ""}) as session:`,
    `    result = session.${result.kind}(`,
    `        unit=${JSON.stringify(request.unit)}, text=${JSON.stringify(request.text)},`,
    `        scope=insights.AnalysisScope.model_validate_json(`,
    `            ${JSON.stringify(JSON.stringify(request.selection))}`,
    "        ),",
    `        seed=${request.seed},`,
    `        sample_size=${request.sample_size ?? "None"},`,
  ];
  if (result.kind === "topics") lines.push(`        topic_count=${request.topic_count},`);
  else
    lines.push(
      `        group_count=${JSON.stringify(request.group_count)},`,
      `        embeddings=insights.LocalEmbeddings(device=${JSON.stringify(request.embeddings?.device ?? "auto")}),`,
    );
  if (request.limits)
    lines.push(
      `        limits=insights.AnalysisLimits.model_validate_json(${JSON.stringify(JSON.stringify(request.limits))}),`,
    );
  lines.push(
    "    )",
    result.kind === "topics"
      ? '    result.timeline().chart(kind="stacked_area", x="period", y="weighted_units", color="label").save("themes.html")'
      : '    result.map().chart(kind="scatter", x="x", y="y", color="label").save("related-chats.html")',
  );
  if (result.kind === "topics")
    lines.push('    result.wordcloud(result.topics[0].id).save("theme.svg")');
  return lines.join("\n");
}
