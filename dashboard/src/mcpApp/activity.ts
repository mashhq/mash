import { type ChartPoint, chartPoints } from "../lib/insightChart";
import { record } from "./bridge";

export const dayMs = 86_400_000;
const dateLabel = new Intl.DateTimeFormat("en", {
  month: "short",
  day: "numeric",
  timeZone: "UTC",
});

export interface Scope {
  start: number;
  end: number;
  nodes?: readonly string[];
}

export function dayLabel(day: string) {
  return dateLabel.format(Date.parse(day));
}

export function readScope(input: unknown): Scope | undefined {
  const scope = record(input);
  if (!scope) return;
  const { start, end, nodes } = scope;
  if (
    typeof start !== "number" ||
    typeof end !== "number" ||
    !Number.isSafeInteger(start) ||
    !Number.isSafeInteger(end) ||
    start < 0 ||
    end <= start ||
    end > 253_402_300_800_000 ||
    end - start > 30 * dayMs
  )
    return;
  if (nodes == null) return { start, end };
  if (
    !Array.isArray(nodes) ||
    nodes.length === 0 ||
    nodes.length > 16 ||
    !nodes.every((node): node is string => typeof node === "string")
  )
    return;
  return { start, end, nodes };
}

function dayStart(value: unknown): number {
  if (typeof value !== "string" || !/^\d{4}-\d{2}-\d{2}$/.test(value)) return NaN;
  return Date.parse(value);
}

function boundedRows(result: unknown, names: readonly string[]) {
  const response = record(result);
  const data = record(response?.structuredContent);
  if (
    response?.isError ||
    !data ||
    !Array.isArray(data.rows) ||
    data.rows.length > 32 ||
    !Array.isArray(data.columns) ||
    data.columns.length !== names.length ||
    typeof data.truncated !== "boolean" ||
    !Array.isArray(data.warnings)
  ) {
    throw new Error("Mash could not return these results.");
  }
  const columns = data.columns.map((column: unknown) => record(column)?.name);
  const indices = names.map((name) => columns.indexOf(name));
  const rows: unknown[][] = [];
  for (const value of data.rows as unknown[]) {
    if (!Array.isArray(value) || value.length !== names.length || indices.includes(-1)) {
      throw new Error("Mash returned an unexpected result.");
    }
    rows.push(indices.map((index) => value[index]));
  }
  const warnings = data.warnings.filter(
    (warning): warning is string => typeof warning === "string",
  );
  if (data.truncated) warnings.unshift("Mash returned a partial result.");
  return { rows, warnings, truncated: data.truncated, hint: record(data.visualization) };
}

export interface ActivityChart {
  readonly points: readonly ChartPoint[];
  readonly categories: readonly string[];
  readonly warnings: readonly string[];
  readonly valueTitle: string;
  readonly categoryTitle: string;
}

export function chartResult(result: unknown, scope: Scope | undefined): ActivityChart {
  const { rows, warnings, truncated, hint } = boundedRows(result, ["day", "chats"]);
  if (hint?.type !== "bar" || hint.x !== "day" || hint.y !== "chats")
    throw new Error("Mash could not return a chart for this request.");
  if (
    !rows.every(([date, count]) => {
      const day = dayStart(date);
      return (
        Number.isFinite(day) &&
        typeof count === "number" &&
        Number.isSafeInteger(count) &&
        count >= 0 &&
        (!scope || (day < scope.end && day + dayMs > scope.start))
      );
    })
  )
    throw new Error("Mash returned unexpected chart values.");
  const points = chartPoints([hint.x, hint.y], rows, {
    kind: hint.type,
    x: hint.x,
    y: hint.y,
    series: "",
  });
  const categories: string[] = [];
  if (scope && !truncated && points.length) {
    for (let day = Math.floor(scope.start / dayMs) * dayMs; day < scope.end; day += dayMs) {
      categories.push(new Date(day).toISOString().slice(0, 10));
    }
  }
  return {
    points,
    categories,
    warnings,
    valueTitle: typeof hint.y_title === "string" ? hint.y_title : "Chats started",
    categoryTitle: typeof hint.x_title === "string" ? hint.x_title : "Day (UTC)",
  };
}

export interface Chat {
  readonly title: string;
  readonly agent: string;
  readonly id: string;
  readonly node: string;
}

export function detailResult(result: unknown) {
  const { rows, warnings } = boundedRows(result, ["title", "agent", "id", "node"]);
  const chats: Chat[] = rows.map(([title, agent, id, node]) => {
    if (
      (title !== null && typeof title !== "string") ||
      typeof agent !== "string" ||
      typeof id !== "string" ||
      typeof node !== "string"
    ) {
      throw new Error("Mash returned unexpected chat details.");
    }
    return { title: title || "Untitled chat", agent, id, node };
  });
  return { chats, warnings };
}
