import {
  type ChartSpec,
  insightRequest,
  list,
  object,
  parseChart,
  type Scalar,
  text,
} from "./insights";
import { parseVegaChart, type VegaChartSpec } from "./vegaChart";

export interface UnitRef {
  readonly source_id: string;
  readonly chat_id: string;
  readonly turn_id?: string | null;
}
export interface ThemeSelection {
  readonly chats?: readonly UnitRef[] | null;
  readonly turns?: readonly UnitRef[] | null;
  readonly start?: string | null;
  readonly end?: string | null;
  readonly projects?: readonly string[] | null;
  readonly agents?: readonly string[] | null;
  readonly sources?: readonly string[] | null;
}
export interface ThemeOptions {
  readonly embeddings?: { readonly recipe: "configured"; readonly device: "auto" | "cpu" };
  readonly limits?: {
    readonly max_units: number;
    readonly max_text_bytes: number;
    readonly timeout_ms: number;
    readonly max_response_bytes: number;
  };
  readonly action: "preview" | "topics" | "clusters";
  readonly unit: "chat" | "turn";
  readonly text: "user" | "dialogue";
  readonly selection: ThemeSelection;
  readonly topic_count: number;
  readonly group_count: "auto" | number;
  readonly seed: number;
  readonly sample_size?: number | null;
}
interface ThemeCoverage {
  readonly selected_units: number;
  readonly empty_units: number;
  readonly eligible_units: number;
  readonly sampled_out_units: number;
  readonly attempted_units: number;
  readonly unusable_units: number;
  readonly analysed_units: number;
  readonly unknown_time_messages: number;
  readonly selected_messages: number;
  readonly text_bytes: number;
  readonly sampled: boolean;
}
export interface ThemeSource {
  readonly id: string;
  readonly node: string;
  readonly revision: number;
  readonly coverage: string;
}
export interface ThemePreview {
  readonly kind: "preview";
  readonly snapshot_id: string;
  readonly unit: "chat" | "turn";
  readonly text: "user" | "dialogue";
  readonly coverage: ThemeCoverage;
  readonly sources: readonly ThemeSource[];
}
export interface ThemeMember {
  readonly first_message_id: string | null;
  readonly ref: UnitRef;
  readonly title: string;
  readonly timestamps: readonly number[];
  readonly weight: number | null;
  readonly cluster_id: string | null;
  readonly x: number | null;
  readonly y: number | null;
}
interface ThemeSummary {
  readonly id: string;
  readonly label: string;
  readonly keywords: readonly string[];
  readonly terms: readonly { readonly term: string; readonly weight: number }[];
  readonly value: number;
}
interface ThemeChart {
  readonly columns: readonly { readonly name: string; readonly type: string }[];
  readonly rows: readonly (readonly Scalar[])[];
  readonly visualization: ChartSpec | null;
  readonly vega_lite: VegaChartSpec | null;
  readonly vega?: VegaChartSpec | null;
  readonly warnings: readonly string[];
}
interface ThemeProvenance {
  readonly operation: "topics" | "clusters";
  readonly snapshot_id: string;
  readonly sources: readonly ThemeSource[];
  readonly executed_at: string;
  readonly run_id: string;
  readonly request: ThemeOptions;
  readonly algorithm: string;
  readonly software: Readonly<Record<string, string>>;
  readonly recipe: string;
  readonly embedding_recipe: string | null;
  readonly embedding_model: string | null;
  readonly device: string;
}
export interface ThemeResult {
  readonly kind: "topics" | "clusters";
  readonly run_id: string;
  readonly unit: "chat" | "turn";
  readonly text: "user" | "dialogue";
  readonly summaries: readonly ThemeSummary[];
  readonly memberships: Readonly<Record<string, readonly ThemeMember[]>>;
  readonly ungrouped_count: number;
  readonly coverage: ThemeCoverage;
  readonly provenance: ThemeProvenance;
  readonly warnings: readonly string[];
  readonly charts: Readonly<Record<string, ThemeChart>>;
}
export function numeric(value: unknown): number {
  if (typeof value !== "number" || !Number.isFinite(value))
    throw new Error("Mash returned an invalid analysis number.");
  return value;
}
function flag(value: unknown): boolean {
  if (typeof value !== "boolean") throw new Error("Mash returned an invalid analysis flag.");
  return value;
}
function parseRef(value: unknown): UnitRef {
  const row = object(value);
  return {
    source_id: text(row.source_id),
    chat_id: text(row.chat_id),
    ...(row.turn_id == null ? {} : { turn_id: text(row.turn_id) }),
  };
}
export function parseThemeOptions(value: unknown): ThemeOptions {
  const row = object(value);
  const selection = object(row.selection);
  if (row.action !== "preview" && row.action !== "topics" && row.action !== "clusters")
    throw new Error("Unsupported analysis.");
  if (row.unit !== "chat" && row.unit !== "turn") throw new Error("Unsupported analysis unit.");
  if (row.text !== "user" && row.text !== "dialogue") throw new Error("Unsupported analysis text.");
  const limits = row.limits == null ? null : object(row.limits);
  const embeddings = row.embeddings == null ? null : object(row.embeddings);
  return {
    action: row.action,
    ...(limits
      ? {
          limits: {
            max_units: numeric(limits.max_units),
            max_text_bytes: numeric(limits.max_text_bytes),
            timeout_ms: numeric(limits.timeout_ms),
            max_response_bytes: numeric(limits.max_response_bytes),
          },
        }
      : {}),
    ...(embeddings
      ? {
          embeddings: {
            recipe: "configured" as const,
            device: embeddings.device === "cpu" ? ("cpu" as const) : ("auto" as const),
          },
        }
      : {}),
    unit: row.unit,
    text: row.text,
    topic_count: numeric(row.topic_count ?? 8),
    group_count:
      row.group_count === "auto" || row.group_count == null ? "auto" : numeric(row.group_count),
    seed: numeric(row.seed ?? 0),
    sample_size: row.sample_size == null ? null : numeric(row.sample_size),
    selection: {
      chats: selection.chats == null ? null : list(selection.chats).map(parseRef),
      turns: selection.turns == null ? null : list(selection.turns).map(parseRef),
      start: selection.start == null ? null : text(selection.start),
      end: selection.end == null ? null : text(selection.end),
      projects: selection.projects == null ? null : list(selection.projects).map(text),
      agents: selection.agents == null ? null : list(selection.agents).map(text),
      sources: selection.sources == null ? null : list(selection.sources).map(text),
    },
  };
}
function coverage(value: unknown): ThemeCoverage {
  const row = object(value);
  return {
    selected_units: numeric(row.selected_units),
    empty_units: numeric(row.empty_units),
    eligible_units: numeric(row.eligible_units),
    sampled_out_units: numeric(row.sampled_out_units),
    attempted_units: numeric(row.attempted_units),
    unusable_units: numeric(row.unusable_units),
    analysed_units: numeric(row.analysed_units),
    unknown_time_messages: numeric(row.unknown_time_messages),
    selected_messages: numeric(row.selected_messages),
    text_bytes: numeric(row.text_bytes),
    sampled: flag(row.sampled),
  };
}
function sources(value: unknown): readonly ThemeSource[] {
  return list(value).map((value) => {
    const row = object(value);
    return {
      id: text(row.id),
      node: text(row.node),
      revision: numeric(row.revision),
      coverage: text(row.coverage),
    };
  });
}
function member(value: unknown): ThemeMember {
  const row = object(value);
  return {
    first_message_id: row.first_message_id == null ? null : text(row.first_message_id),
    ref: parseRef(row.ref),
    title: text(row.title),
    timestamps: list(row.timestamps).map(numeric),
    weight: row.weight == null ? null : numeric(row.weight),
    cluster_id: row.cluster_id == null ? null : text(row.cluster_id),
    x: row.x == null ? null : numeric(row.x),
    y: row.y == null ? null : numeric(row.y),
  };
}
function chart(value: unknown): ThemeChart {
  const row = object(value);
  const columns = list(row.columns).map((value) => {
    const column = object(value);
    return { name: text(column.name), type: text(column.type) };
  });
  const rows = list(row.rows).map((value) => {
    const cells = list(value).map((cell) =>
      cell === null || typeof cell === "string" || typeof cell === "boolean" ? cell : numeric(cell),
    );
    if (cells.length !== columns.length) throw new Error("Mash returned mismatched chart columns.");
    return cells;
  });
  return {
    columns,
    rows,
    visualization: parseChart(row.visualization),
    vega_lite: parseVegaChart(row.vega_lite),
    ...(row.vega === undefined ? {} : { vega: parseVegaChart(row.vega) }),
    warnings: list(row.warnings).map(text),
  };
}
function topicTerms(value: unknown): ThemeSummary["terms"] {
  const terms = value === undefined ? [] : list(value);
  if (terms.length > 25) throw new Error("Mash returned too many theme terms.");
  return terms.map((value) => {
    const row = object(value);
    const term = text(row.term);
    const weight = numeric(row.weight);
    if (!term || weight <= 0 || weight > 1) throw new Error("Mash returned an invalid theme term.");
    return { term, weight };
  });
}
export function parseThemeResult(value: unknown): ThemeResult {
  const row = object(value);
  if (row.kind !== "topics" && row.kind !== "clusters")
    throw new Error("Unsupported Themes result.");
  if (row.format_version !== 1) throw new Error("This Themes result needs a newer dashboard.");
  const provenance = object(row.provenance);
  const request = parseThemeOptions(provenance.request);
  const summaries = list(row.kind === "topics" ? row.topics : row.clusters).map((value) => {
    const item = object(value);
    return {
      id: text(item.id),
      label: text(item.label),
      keywords: list(item.keywords).map(text),
      terms: row.kind === "topics" ? topicTerms(item.terms) : [],
      value: numeric(row.kind === "topics" ? item.weighted_units : item.unit_count),
    };
  });
  const memberships: Record<string, readonly ThemeMember[]> = {};
  if (row.kind === "topics") {
    const units = list(row.units).map(member);
    for (const [key, values] of Object.entries(object(row.topic_weights))) {
      const weights = list(values).map(numeric);
      if (weights.length !== units.length)
        throw new Error("Mash returned mismatched theme memberships.");
      memberships[key] = units
        .map((unit, index) => ({ ...unit, weight: weights[index] ?? 0 }))
        .filter((unit) => unit.weight > 0)
        .sort((a, b) => b.weight - a.weight);
    }
  } else
    for (const item of list(row.membership).map(member)) {
      const key = item.cluster_id ?? "ungrouped";
      memberships[key] = [...(memberships[key] ?? []), item];
    }
  return {
    kind: row.kind,
    run_id: text(row.run_id),
    unit: request.unit,
    text: request.text,
    summaries,
    memberships,
    ungrouped_count: row.kind === "clusters" ? numeric(row.ungrouped_count) : 0,
    coverage: coverage(row.coverage),
    warnings: list(row.warnings).map(text),
    charts: Object.fromEntries(
      Object.entries(object(row.charts)).map(([key, value]) => [key, chart(value)]),
    ),
    provenance: {
      operation: row.kind,
      snapshot_id: text(provenance.snapshot_id),
      sources: sources(provenance.sources),
      executed_at: text(provenance.executed_at),
      run_id: text(provenance.run_id),
      request,
      algorithm: text(provenance.algorithm),
      software: Object.fromEntries(
        Object.entries(object(provenance.software)).map(([key, value]) => [key, text(value)]),
      ),
      recipe: text(provenance.recipe),
      embedding_recipe:
        provenance.embedding_recipe == null ? null : text(provenance.embedding_recipe),
      embedding_model: provenance.embedding_model == null ? null : text(provenance.embedding_model),
      device: text(provenance.device),
    },
  };
}
export async function runThemes(
  scope: "local" | "shared",
  request: ThemeOptions,
  signal: AbortSignal,
): Promise<ThemeResult> {
  return parseThemeResult(await insightRequest("analysis", signal, { scope, request }));
}
export async function previewThemes(
  scope: "local" | "shared",
  request: ThemeOptions,
  signal: AbortSignal,
): Promise<ThemePreview> {
  const row = object(
    await insightRequest("analysis", signal, { scope, request: { ...request, action: "preview" } }),
  );
  if (row.kind !== "preview") throw new Error("Mash did not return an analysis preview.");
  return {
    kind: "preview",
    snapshot_id: text(row.snapshot_id),
    unit: request.unit,
    text: request.text,
    coverage: coverage(row.coverage),
    sources: sources(row.sources),
  };
}

export interface ThemeChat {
  readonly source_id: string;
  readonly id: string;
  readonly title: string;
  readonly agent: string;
  readonly project: string | null;
  readonly started_at: string | null;
  readonly updated_at: string | null;
}
export async function themeCatalog(
  scope: "local" | "shared",
  signal: AbortSignal,
): Promise<{ sources: readonly ThemeSource[]; chats: readonly ThemeChat[]; truncated: boolean }> {
  const body = object(await insightRequest(`chats?scope=${scope}`, signal));
  return {
    sources: sources(body.sources),
    truncated: flag(body.truncated),
    chats: list(body.chats).map((value) => {
      const row = object(value);
      return {
        source_id: text(row.source_id),
        id: text(row.id),
        title: row.title == null ? "Untitled chat" : text(row.title) || "Untitled chat",
        agent: text(row.agent),
        project: row.project == null ? null : text(row.project),
        started_at: row.started_at == null ? null : new Date(numeric(row.started_at)).toISOString(),
        updated_at: row.updated_at == null ? null : new Date(numeric(row.updated_at)).toISOString(),
      };
    }),
  };
}
