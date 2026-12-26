import { insightRequest, list, object, parseChart, text } from "./insights";
import { parseProjectTimeline } from "./projectTimeline";
import { parseThemeControls, parseThemePresentation } from "./themeControls";
import {
  parsePreparation,
  parseQualification,
  parseTermBasis,
  parseTopicMerges,
} from "./themeMetadata";
import type {
  ThemeChart,
  ThemeCoverage,
  ThemeMember,
  ThemeOptions,
  ThemePreview,
  ThemeProvenance,
  ThemeResult,
  ThemeSource,
  ThemeSummary,
  UnitRef,
} from "./themeTypes";

export type {
  ThemeMember,
  ThemeOptions,
  ThemePreview,
  ThemeResult,
  ThemeSelection,
  ThemeSource,
  UnitRef,
} from "./themeTypes";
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
    ...(row.memory_id == null ? {} : { memory_id: text(row.memory_id) }),
  };
}
export function parseThemeOptions(value: unknown): ThemeOptions {
  const row = object(value);
  const selection = object(row.selection);
  if (row.action !== "preview" && row.action !== "topics" && row.action !== "clusters")
    throw new Error("Unsupported analysis.");
  if (row.unit !== "chat" && row.unit !== "turn") throw new Error("Unsupported analysis unit.");
  if (row.text !== "user" && row.text !== "dialogue") throw new Error("Unsupported analysis text.");
  if (
    row.inputs !== undefined &&
    row.inputs !== "chats" &&
    row.inputs !== "memories" &&
    row.inputs !== "both"
  )
    throw new Error("Unsupported analysis inputs.");
  const limits = row.limits == null ? null : object(row.limits);
  const embeddings = row.embeddings == null ? null : object(row.embeddings);
  const controls = row.controls === undefined ? undefined : parseThemeControls(row.controls);
  const timeline = row.timeline == null ? null : object(row.timeline);
  if (
    timeline &&
    timeline.interval !== "day" &&
    timeline.interval !== "week" &&
    timeline.interval !== "month"
  )
    throw new Error("Unsupported timeline interval.");
  if (controls?.acknowledgement_mode === "context" && row.unit !== "turn")
    throw new Error("Acknowledgement context requires analysis by turn.");
  const topicCount = row.topic_count === "auto" ? "auto" : numeric(row.topic_count ?? 8);
  if (
    row.action === "clusters" &&
    controls?.cluster_algorithm === "semantic" &&
    typeof row.group_count === "number"
  )
    throw new Error("Semantic grouping requires an automatic group count.");
  if (
    topicCount === "auto"
      ? controls?.topic_algorithm !== "bertopic" && !controls?.categories.length
      : !Number.isInteger(topicCount) || topicCount < 1 || topicCount > 50
  )
    throw new Error("Mash returned an invalid theme count.");
  return {
    action: row.action,
    ...(timeline
      ? {
          timeline: {
            interval: timeline.interval as "day" | "week" | "month",
            min_share: numeric(timeline.min_share),
            min_units: numeric(timeline.min_units),
          },
        }
      : {}),
    ...(controls === undefined ? {} : { controls }),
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
    ...(row.inputs == null || row.inputs === "chats" ? {} : { inputs: row.inputs }),
    topic_count: topicCount,
    group_count:
      row.group_count === "auto" || row.group_count == null ? "auto" : numeric(row.group_count),
    seed: numeric(row.seed ?? 0),
    sample_size: row.sample_size == null ? null : numeric(row.sample_size),
    ...(row.time_zone == null ? {} : { time_zone: text(row.time_zone) }),
    selection: {
      chats: selection.chats == null ? null : list(selection.chats).map(parseRef),
      turns: selection.turns == null ? null : list(selection.turns).map(parseRef),
      start: selection.start == null ? null : text(selection.start),
      end: selection.end == null ? null : text(selection.end),
      projects: selection.projects == null ? null : list(selection.projects).map(text),
      agents: selection.agents == null ? null : list(selection.agents).map(text),
      ...(selection.exporters == null ? {} : { exporters: list(selection.exporters).map(text) }),
      sources: selection.sources == null ? null : list(selection.sources).map(text),
    },
  };
}
function coverage(value: unknown): ThemeCoverage {
  const row = object(value);
  const acknowledgementCount = numeric(
    row.acknowledgement_excluded_units === undefined ? 0 : row.acknowledgement_excluded_units,
  );
  if (!Number.isSafeInteger(acknowledgementCount) || acknowledgementCount < 0)
    throw new Error("Mash returned an invalid acknowledgement count.");
  return {
    subagent_excluded_units: numeric(row.subagent_excluded_units ?? 0),
    acknowledgement_excluded_units: acknowledgementCount,
    cleaned_empty_units: numeric(row.cleaned_empty_units ?? 0),
    focus_excluded_units: numeric(row.focus_excluded_units ?? 0),
    unclassified_units: numeric(row.unclassified_units ?? 0),
    selected_units: numeric(row.selected_units),
    empty_units: numeric(row.empty_units),
    eligible_units: numeric(row.eligible_units),
    sampled_out_units: numeric(row.sampled_out_units),
    attempted_units: numeric(row.attempted_units),
    unusable_units: numeric(row.unusable_units),
    analysed_units: numeric(row.analysed_units),
    unknown_time_messages: numeric(row.unknown_time_messages),
    selected_messages: numeric(row.selected_messages),
    memory_units: numeric(row.memory_units ?? 0),
    memory_evidence_overlap_units: numeric(row.memory_evidence_overlap_units ?? 0),
    text_bytes: numeric(row.text_bytes),
    sampled: flag(row.sampled),
  };
}
function sources(value: unknown): readonly ThemeSource[] {
  return list(value).map((value) => {
    const row = object(value);
    return {
      id: text(row.id),
      schema_version: row.schema_version == null ? null : numeric(row.schema_version),
      node: text(row.node),
      revision: numeric(row.revision),
      record_revision: row.record_revision == null ? null : text(row.record_revision),
      coverage: text(row.coverage),
    };
  });
}
function member(value: unknown): ThemeMember {
  const row = object(value);
  return {
    project: row.project == null ? null : text(row.project),
    project_known: row.project_known === undefined ? false : flag(row.project_known),
    context_refs: list(row.context_refs === undefined ? [] : row.context_refs).map(parseRef),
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
    provenance: row.provenance == null ? null : parseProvenance(row.provenance),
    columns,
    rows,
    visualization: parseChart(row.visualization),
    warnings: list(row.warnings).map(text),
  };
}
function parseProvenance(value: unknown): ThemeProvenance {
  const row = object(value);
  if (row.operation !== "topics" && row.operation !== "clusters")
    throw new Error("Unsupported analysis provenance.");
  return {
    operation: row.operation,
    source_revision: text(row.source_revision),
    sources: sources(row.sources),
    executed_at: text(row.executed_at),
    run_id: text(row.run_id),
    request: parseThemeOptions(row.request),
    algorithm: text(row.algorithm),
    software: Object.fromEntries(
      Object.entries(object(row.software)).map(([key, value]) => [key, text(value)]),
    ),
    recipe: text(row.recipe),
    embedding_recipe: row.embedding_recipe == null ? null : text(row.embedding_recipe),
    embedding_model: row.embedding_model == null ? null : text(row.embedding_model),
    device: text(row.device),
    precision: row.precision === undefined ? "float64" : text(row.precision),
    input_fingerprint: row.input_fingerprint == null ? null : text(row.input_fingerprint),
    presentation: parseThemePresentation(row.presentation),
    topic_merges: parseTopicMerges(row.topic_merges),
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
  const projection = row.projection == null ? null : object(row.projection);
  if (
    projection &&
    projection.method !== "pca" &&
    projection.method !== "tsne" &&
    projection.method !== "umap"
  )
    throw new Error("Unsupported map projection.");
  if (
    projection?.reason != null &&
    projection.reason !== "insufficient_units" &&
    projection.reason !== "insufficient_variation"
  )
    throw new Error("Unsupported map projection status.");
  const scoreKind = row.score_kind ?? "mixture";
  if (scoreKind !== "mixture" && scoreKind !== "cosine_similarity" && scoreKind !== "assignment")
    throw new Error("Unsupported theme score.");
  const summaries = list(row.kind === "topics" ? row.topics : row.clusters).map((value) => {
    const item = object(value);
    return {
      id: text(item.id),
      ...(item.representative_units === undefined
        ? {}
        : { representative_units: list(item.representative_units).map(parseRef) }),
      signature: item.signature == null ? null : text(item.signature),
      qualification: parseQualification(item.qualification),
      label: text(item.label),
      keywords: list(item.keywords).map(text),
      terms: row.kind === "topics" ? topicTerms(item.terms) : [],
      term_basis: parseTermBasis(item.term_basis),
      value: numeric(
        row.kind === "topics"
          ? scoreKind === "mixture"
            ? item.weighted_units
            : item.matched_units
          : item.unit_count,
      ),
    };
  });
  const memberships: Record<string, readonly ThemeMember[]> = {};
  const allMemberships: Record<string, readonly ThemeMember[]> = {};
  const units = row.kind === "topics" ? list(row.units).map(member) : [];
  if (row.kind === "topics") {
    for (const [key, values] of Object.entries(object(row.topic_weights))) {
      const weights = list(values).map(numeric);
      if (weights.length !== units.length)
        throw new Error("Mash returned mismatched theme memberships.");
      if (scoreKind === "assignment" && weights.some((weight) => weight !== 0 && weight !== 1))
        throw new Error("Mash returned an invalid theme assignment.");
      allMemberships[key] = units
        .map((unit, index) => ({ ...unit, weight: weights[index] ?? 0 }))
        .sort((a, b) => b.weight - a.weight);
      memberships[key] = allMemberships[key].filter(
        (unit) =>
          (unit.weight ?? 0) > 0 &&
          (unit.weight ?? 0) >=
            (summaries.find((summary) => summary.id === key)?.qualification?.threshold ?? 0),
      );
    }
    const unclassified = list(row.unclassified ?? []).map(member);
    if (unclassified.length) memberships.unclassified = unclassified;
  } else
    for (const item of list(row.membership).map(member)) {
      const key = item.cluster_id ?? "ungrouped";
      memberships[key] = [...(memberships[key] ?? []), item];
    }
  return {
    phases: parseProjectTimeline(
      row.phases,
      units.length,
      summaries.map((summary) => summary.id),
    ),
    timelineUnits: units,
    score_kind: scoreKind,
    projection: projection
      ? {
          method:
            projection.method === "umap" ? "umap" : projection.method === "tsne" ? "tsne" : "pca",
          seed: numeric(projection.seed),
          perplexity: projection.perplexity == null ? null : numeric(projection.perplexity),
          fitted: projection.fitted === undefined ? true : flag(projection.fitted),
          reason:
            projection.reason === "insufficient_units" ||
            projection.reason === "insufficient_variation"
              ? projection.reason
              : null,
        }
      : null,
    preparation_changes: parsePreparation(row.preparation_changes),
    acknowledgement_excluded: list(
      row.acknowledgement_excluded === undefined ? [] : row.acknowledgement_excluded,
    ).map(member),
    focus_excluded: list(row.focus_excluded ?? []).map((value) => {
      const excluded = object(value);
      return { member: member(excluded.member), similarity: numeric(excluded.similarity) };
    }),
    kind: row.kind,
    run_id: text(row.run_id),
    unit: request.unit,
    text: request.text,
    summaries,
    memberships,
    all_memberships: row.kind === "topics" ? allMemberships : memberships,
    ungrouped_count: row.kind === "clusters" ? numeric(row.ungrouped_count) : 0,
    coverage: coverage(row.coverage),
    warnings: list(row.warnings).map(text),
    charts: Object.fromEntries(
      Object.entries(object(row.charts)).map(([key, value]) => [key, chart(value)]),
    ),
    provenance: parseProvenance(row.provenance),
  };
}
export function supportingExamples(result: ThemeResult, id: string): readonly ThemeMember[] {
  const summary = result.summaries.find((item) => item.id === id);
  if (!summary) return [];
  const members = result.memberships[id] ?? [];
  if (summary.representative_units === undefined) return members.slice(0, 3);
  const examples: ThemeMember[] = [];
  for (const ref of summary.representative_units) {
    const member = members.find(
      (item) =>
        item.ref.source_id === ref.source_id &&
        item.ref.chat_id === ref.chat_id &&
        (item.ref.turn_id ?? null) === (ref.turn_id ?? null),
    );
    if (member && !examples.includes(member)) examples.push(member);
    if (examples.length === 3) break;
  }
  return examples;
}
export async function runThemes(request: ThemeOptions, signal: AbortSignal): Promise<ThemeResult> {
  return parseThemeResult(await insightRequest("analysis", signal, { request }));
}
export async function previewThemes(
  request: ThemeOptions,
  signal: AbortSignal,
): Promise<ThemePreview> {
  const row = object(
    await insightRequest("analysis", signal, {
      request: { ...request, timeline: null, action: "preview" },
    }),
  );
  if (row.kind !== "preview") throw new Error("Mash did not return an analysis preview.");
  return {
    kind: "preview",
    preparation_changes: parsePreparation(row.preparation_changes),
    source_revision: text(row.source_revision),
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
  signal: AbortSignal,
): Promise<{ sources: readonly ThemeSource[]; chats: readonly ThemeChat[]; truncated: boolean }> {
  const body = object(await insightRequest("chats", signal));
  return {
    sources: sources(body.sources),
    truncated: flag(body.truncated),
    chats: list(body.chats).map((value) => {
      const row = object(value);
      return {
        source_id: text(row.source_id),
        id: text(row.id),
        title: row.title == null ? "Untitled chat" : text(row.title) || "Untitled chat",
        agent: row.agent === "custom" ? customAgent(text(row.id)) : text(row.agent),
        project: row.project == null ? null : text(row.project),
        started_at: row.started_at == null ? null : new Date(numeric(row.started_at)).toISOString(),
        updated_at: row.updated_at == null ? null : new Date(numeric(row.updated_at)).toISOString(),
      };
    }),
  };
}

import { customAgent } from "./agents";
