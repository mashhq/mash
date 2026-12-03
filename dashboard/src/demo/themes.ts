import { type ChartSpec, object, type Scalar, text } from "../lib/insights";
import { parseThemeOptions, type ThemeOptions } from "../lib/themes";
import { chats } from "./history";
import { themeCloudFixture, themeTerms } from "./themeClouds";

const saved = new Map<string, Record<string, unknown>>();
let serial = 1;
const labels = [
  "tests · reliability",
  "schema · migration",
  "deploy · infrastructure",
  "design · interface",
  "search · retrieval",
  "auth · permissions",
  "billing · invoices",
  "docs · onboarding",
];
const sources = [...new Set(chats.map((chat) => chat.machine))].map((node) => ({
  id: `demo-${node}`,
  node,
  revision: 1,
  record_revision: "demo-1",
  schema_version: 62,
  coverage: "complete" as const,
}));

export function themeCatalogFixture(now: number) {
  return {
    sources,
    truncated: false,
    chats: chats.map((chat) => ({
      source_id: `demo-${chat.machine}`,
      id: chat.id,
      title: chat.title,
      agent: chat.agent,
      project: chat.project,
      repository: chat.repository,
      started_at: now - chat.daysAgo * 86_400_000,
      updated_at: now - chat.daysAgo * 86_400_000,
    })),
  };
}

export function themeFixture(options: ThemeOptions, now: number): Record<string, unknown> {
  const selection = options.selection;
  const selected = chats.filter((chat) => {
    const source = `demo-${chat.machine}`;
    const date = now - chat.daysAgo * 86_400_000;
    return (
      (!selection.chats ||
        selection.chats.some((ref) => ref.source_id === source && ref.chat_id === chat.id)) &&
      (!selection.turns ||
        selection.turns.some((ref) => ref.source_id === source && ref.chat_id === chat.id)) &&
      (!selection.start || date >= Date.parse(selection.start)) &&
      (!selection.end || date < Date.parse(selection.end)) &&
      (!selection.projects || selection.projects.includes(chat.project)) &&
      (!selection.agents || selection.agents.includes(chat.agent)) &&
      (!selection.sources || selection.sources.includes(source))
    );
  });
  const units = selected.flatMap((chat, index) => {
    const entries =
      options.unit === "turn" ? chat.messages.filter((message) => message.role === "user") : [null];
    return entries.flatMap((_, turn) => {
      const ref = {
        source_id: `demo-${chat.machine}`,
        chat_id: chat.id,
        turn_id: options.unit === "turn" ? `${chat.id}-turn-${turn}` : null,
      };
      if (
        selection.turns &&
        !selection.turns.some(
          (item) =>
            item.source_id === ref.source_id &&
            item.chat_id === ref.chat_id &&
            item.turn_id === ref.turn_id,
        )
      )
        return [];
      return [
        {
          ref,
          title: chat.title,
          timestamps: [now - chat.daysAgo * 86_400_000],
          weight: null,
          cluster_id: null,
          ungrouped_reason: null,
          x: (index % 4) * 3 + Math.sin(index * 2 + turn),
          y: Math.floor(index / 4) + Math.cos(index + turn),
        },
      ];
    });
  });
  const coverage = {
    selected_units: units.length,
    empty_units: 0,
    eligible_units: units.length,
    sampled_out_units: 0,
    attempted_units: units.length,
    unusable_units: 0,
    analysed_units: options.action === "preview" ? 0 : units.length,
    unknown_time_messages: 0,
    selected_messages: selected.reduce((sum, chat) => sum + chat.messages.length, 0),
    text_bytes: 4096,
    sampled: false,
  };
  const common = {
    kind: options.action,
    snapshot_id: "demo-silver-1",
    unit: options.unit,
    text: options.text,
    coverage,
    sources,
  };
  if (options.action === "preview") return common;
  const provenance = {
    operation: options.action,
    snapshot_id: "demo-silver-1",
    sources,
    executed_at: new Date(now).toISOString(),
    run_id: `demo-${options.action}-${now}`,
    request: options,
    input_fingerprint: "synthetic-history",
    algorithm:
      options.action === "topics"
        ? "TF-IDF + seeded NMF (illustrative demo)"
        : "Local embeddings + clustering (illustrative demo)",
    software: { demo: "1" },
    recipe: "synthetic-dialogue-v1",
    embedding_recipe: null,
    embedding_model: null,
    device: "cpu",
    precision: "float64",
  };
  const count = Math.max(
    1,
    Math.min(
      options.action === "topics"
        ? options.topic_count
        : options.group_count === "auto"
          ? 4
          : options.group_count,
      units.length,
    ),
  );
  const groups = Array.from({ length: count }, (_, index) => ({
    id: `group-${index}`,
    label: labels[index % labels.length] ?? "Other work",
    keywords: (labels[index % labels.length] ?? "other").split(" · "),
    label_method: "keywords",
    representative_units: units
      .filter((_, n) => n % count === index)
      .slice(0, 3)
      .map((unit) => unit.ref),
  }));
  const weights = Object.fromEntries(
    groups.map((group, index) => [
      group.id,
      units.map((_, n) => (n % count === index ? 0.8 + 0.2 / count : 0.2 / count)),
    ]),
  );
  function chart(
    names: string[],
    rows: Scalar[][],
    visualization: ChartSpec,
  ): Record<string, unknown> {
    const values = rows.map((row, __mash_row) => ({
      ...Object.fromEntries(names.map((name, index) => [name, row[index]])),
      __mash_row,
    }));
    return {
      columns: names.map((name, index) => ({
        name,
        type: typeof rows[0]?.[index] === "number" ? "DOUBLE" : "VARCHAR",
      })),
      rows,
      visualization,
      warnings: [],
      truncated: false,
      provenance,
      vega_lite: {
        $schema: "https://vega.github.io/schema/vega-lite/v5.json",
        data: { values },
        mark: {
          type:
            visualization.type === "stacked_area"
              ? "area"
              : visualization.type === "scatter"
                ? "point"
                : "bar",
          tooltip: true,
          filled: true,
          ...(visualization.type === "scatter" ? { size: 64, opacity: 0.8 } : {}),
        },
        encoding: {
          x: {
            field: visualization.x,
            type:
              visualization.type === "scatter"
                ? "quantitative"
                : visualization.type === "stacked_area"
                  ? "temporal"
                  : "nominal",
            title: null,
            ...(visualization.type === "scatter" ? { axis: null } : {}),
          },
          y: {
            field: visualization.y,
            type: "quantitative",
            title: null,
            ...(visualization.type === "scatter" ? { axis: null } : {}),
          },
          ...(visualization.color
            ? {
                color: {
                  field: visualization.color,
                  type: "nominal",
                  title: null,
                  sort: null,
                  scale: { domain: groups.map((group) => group.label) },
                },
              }
            : {}),
        },
      },
    };
  }
  const warnings = [
    "Made-up demo history. Run this view in your installation to analyse your own chats.",
  ];
  if (options.action === "topics") {
    const topics = groups.map((group, index) => ({
      ...group,
      terms: themeTerms(index),
      weighted_units: weights[group.id]?.reduce((sum, value) => sum + value, 0) ?? 0,
    }));
    const timeline = topics.flatMap((topic) => {
      const days = new Map<string, number>();
      units.forEach((unit, index) => {
        const day = new Date(unit.timestamps[0] ?? now).toISOString().slice(0, 10);
        days.set(day, (days.get(day) ?? 0) + (weights[topic.id]?.[index] ?? 0));
      });
      return [...days]
        .sort(([a], [b]) => a.localeCompare(b))
        .map(([day, weight]) => [day, topic.id, topic.label, weight]);
    });
    return {
      ...common,
      format_version: 1,
      run_id: provenance.run_id,
      topics,
      units,
      topic_weights: weights,
      provenance,
      warnings,
      charts: {
        ...Object.fromEntries(
          topics.map((topic) => [`wordcloud:${topic.id}`, themeCloudFixture(topic)]),
        ),
        summary: chart(
          ["topic_id", "label", "weighted_units"],
          topics.map((topic) => [topic.id, topic.label, topic.weighted_units]),
          { type: "bar", x: "label", y: "weighted_units", color: "label", title: "Themes" },
        ),
        timeline: chart(["period", "topic_id", "label", "weighted_units"], timeline, {
          type: "stacked_area",
          x: "period",
          y: "weighted_units",
          color: "label",
          title: "Themes over time",
        }),
      },
    };
  }
  const clusters = groups.map((group, index) => ({
    ...group,
    unit_count: units.filter((_, n) => n % count === index).length,
  }));
  const membership = units.map((unit, index) => ({
    ...unit,
    cluster_id: groups[index % count]?.id ?? null,
  }));
  return {
    ...common,
    format_version: 1,
    run_id: provenance.run_id,
    clusters,
    membership,
    ungrouped_count: 0,
    provenance,
    warnings,
    charts: {
      summary: chart(
        ["cluster_id", "label", "unit_count"],
        clusters.map((group) => [group.id, group.label, group.unit_count]),
        { type: "bar", x: "label", y: "unit_count", color: "label", title: "Related chats" },
      ),
      map: chart(
        ["x", "y", "cluster_id", "label", "source_id", "chat_id", "turn_id", "title"],
        membership.map((unit) => [
          unit.x,
          unit.y,
          unit.cluster_id,
          groups.find((group) => group.id === unit.cluster_id)?.label ?? "Ungrouped",
          unit.ref.source_id,
          unit.ref.chat_id,
          unit.ref.turn_id,
          unit.title,
        ]),
        { type: "scatter", x: "x", y: "y", color: "label", title: "Related chats" },
      ),
    },
  };
}

export function themeSavedFixtures(): readonly unknown[] {
  return [...saved.values()];
}

export function themeDemo(
  path: string,
  request: Record<string, unknown>,
  now: number,
): { status: number; body: unknown } | null {
  if (path === "/api/insights/analysis")
    return { status: 200, body: themeFixture(parseThemeOptions(request.request), now) };
  const id = typeof request.id === "string" ? request.id : "";
  const existing = saved.get(id);
  const definition = request.definition == null ? null : object(request.definition);
  if (!existing && definition?.analysis == null) return null;
  if (existing && request.action !== "get" && existing.revision !== request.expected_revision)
    throw new Error("This view changed. Reopen it before trying again.");
  if (request.action === "get")
    return { status: 200, body: { reports: [existing], deleted: null } };
  if (request.action === "delete") {
    saved.delete(id);
    return { status: 200, body: { reports: [], deleted: id } };
  }
  if (request.action === "refresh" && existing) {
    const definition = object(existing.definition);
    let options = parseThemeOptions(definition.analysis);
    if (definition.period) {
      const period = object(definition.period);
      options = {
        ...options,
        selection: {
          ...options.selection,
          start: new Date(now - Number(period.days) * 86_400_000).toISOString(),
          end: new Date(now).toISOString(),
        },
      };
    }
    const next = {
      ...existing,
      result: themeFixture(options, now),
      needs_refresh: false,
      revision: Number(existing.revision) + 1,
      updated_at: new Date(now).toISOString(),
    };
    saved.set(id, next);
    return { status: 200, body: { reports: [next], deleted: null } };
  }
  if (request.action === "save" && definition) {
    text(definition.name);
    parseThemeOptions(definition.analysis);
    const id = `theme${String(serial++).padStart(27, "0")}`;
    const next = {
      id,
      revision: 1,
      definition,
      result: null,
      needs_refresh: true,
      created_at: new Date(now).toISOString(),
      updated_at: new Date(now).toISOString(),
    };
    saved.set(id, next);
    return { status: 200, body: { reports: [next], deleted: null } };
  }
  throw new Error("Unsupported saved view action.");
}
