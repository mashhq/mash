import { providerOf } from "../lib/agents";
import { type ChartSpec, object, type Scalar, text } from "../lib/insights";
import { defaultThemeControls } from "../lib/themeControls";
import { parseThemeOptions, type ThemeOptions } from "../lib/themes";
import { chats } from "./history";
import { projectTimelineFixture } from "./projectTimeline";
import { demoDate, demoMonth } from "./reflection";
import { themeChartFixture } from "./themeChart";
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
      agent: providerOf(chat.agent),
      is_subagent: false,
      started: "interactive" as const,
      project: chat.project,
      repository: chat.repository,
      started_at: now - chat.daysAgo * 86_400_000,
      updated_at: now - chat.daysAgo * 86_400_000,
    })),
  };
}

export function themeFixture(options: ThemeOptions, now: number): Record<string, unknown> {
  const controls = options.controls ?? defaultThemeControls();
  const categories = options.action === "topics" ? controls.categories : [];
  const assignment =
    options.action === "topics" &&
    controls.topic_algorithm === "bertopic" &&
    categories.length === 0;
  const automatic = assignment && options.topic_count === "auto";
  const counted = assignment || categories.length > 0;
  const selection = options.selection;
  const month = demoMonth(selection.start, selection.end, now);
  const selected = chats.filter((chat) => {
    const source = `demo-${chat.machine}`;
    const date = demoDate(chat, now, month);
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
          timestamps: [demoDate(chat, now, month)],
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
    source_revision: "demo-history-1",
    unit: options.unit,
    text: options.text,
    coverage,
    sources,
  };
  if (options.action === "preview") return common;
  if (options.action === "topics" && automatic && units.length < 5)
    throw new Error(
      "Automatic BERTopic needs at least 5 usable chats or turns. Choose a fixed theme count for this selection.",
    );
  const provenance = {
    operation: options.action,
    source_revision: "demo-history-1",
    sources,
    executed_at: new Date(now).toISOString(),
    run_id: `demo-${options.action}-${now}`,
    request: options,
    input_fingerprint: "synthetic-history",
    algorithm:
      options.action === "topics"
        ? `${assignment ? "BERTopic semantic groups" : categories.length ? "Local category similarity" : `TF-IDF + seeded ${controls.topic_algorithm.toUpperCase()}`} (illustrative demo)`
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
        ? categories.length || (options.topic_count === "auto" ? 4 : options.topic_count)
        : options.group_count === "auto"
          ? 4
          : options.group_count,
      units.length,
    ),
  );
  const groups = Array.from({ length: count }, (_, index) => ({
    id: `group-${index}`,
    signature: categories[index]
      ? `category:${categories[index].id}`
      : assignment
        ? `demo-bertopic-${options.topic_count}-${index}`
        : `demo-${options.action}-${index}`,
    label: categories[index]?.name ?? labels[index % labels.length] ?? "Other work",
    keywords: (labels[index % labels.length] ?? "other").split(" · "),
    label_method: categories.length ? "supplied" : "keywords",
    representative_units: units
      .filter((_, n) => n % count === index && (!automatic || n % 7 !== 0))
      .slice(0, 3)
      .map((unit) => unit.ref),
  }));
  const weights = Object.fromEntries(
    groups.map((group, index) => [
      group.id,
      units.map((_, n) =>
        assignment
          ? Number(n % count === index && (!automatic || n % 7 !== 0))
          : n % count === index
            ? 0.8 + 0.2 / count
            : 0.2 / count,
      ),
    ]),
  );
  const chart = (names: string[], rows: Scalar[][], visualization: ChartSpec) =>
    themeChartFixture(names, rows, visualization, provenance);
  const warnings = [
    "Made-up demo history. Run this view in your installation to analyse your own chats.",
  ];
  if (options.action === "topics") {
    const threshold = Math.max(
      controls.qualification.min_weight,
      categories.length ? controls.category_threshold : 0,
    );
    const topics = groups.map((group, index) => {
      const supporting = units.filter(
        (_, n) => (weights[group.id]?.[n] ?? 0) > 0 && (weights[group.id]?.[n] ?? 0) >= threshold,
      );
      const chatCount = new Set(
        supporting.map((unit) => `${unit.ref.source_id}:${unit.ref.chat_id}`),
      ).size;
      const days = new Set(
        supporting.flatMap((unit) =>
          unit.timestamps.map((time) => new Date(time).toISOString().slice(0, 10)),
        ),
      ).size;
      const projects = new Set(
        selected
          .filter((chat) =>
            supporting.some(
              (unit) =>
                unit.ref.chat_id === chat.id && unit.ref.source_id === `demo-${chat.machine}`,
            ),
          )
          .map((chat) => chat.project),
      ).size;
      const reasons = [
        supporting.length < controls.qualification.min_units ? "min_units" : null,
        chatCount < controls.qualification.min_chats ? "min_chats" : null,
        days < controls.qualification.min_days ? "min_days" : null,
        projects < controls.qualification.min_projects ? "min_projects" : null,
      ].filter(Boolean);
      return {
        ...group,
        terms: themeTerms(index),
        weighted_units: counted
          ? null
          : (weights[group.id]?.reduce((sum, value) => sum + value, 0) ?? 0),
        matched_units: counted ? supporting.length : null,
        qualification: {
          status: reasons.length ? "excluded" : "qualified",
          chats: chatCount,
          days,
          projects,
          units: supporting.length,
          threshold,
          reasons,
        },
      };
    });
    const timeline = topics.flatMap((topic) => {
      const days = new Map<string, number>();
      units.forEach((unit, index) => {
        const day = new Date(unit.timestamps[0] ?? now).toISOString().slice(0, 10);
        const weight = weights[topic.id]?.[index] ?? 0;
        days.set(
          day,
          (days.get(day) ?? 0) + (counted ? (weight > 0 && weight >= threshold ? 1 : 0) : weight),
        );
      });
      return [...days]
        .sort(([a], [b]) => a.localeCompare(b))
        .map(([day, weight]) => [day, topic.id, topic.label, weight]);
    });
    const unclassified = counted
      ? units.filter((_, index) =>
          groups.every(
            (group) =>
              (weights[group.id]?.[index] ?? 0) === 0 ||
              (weights[group.id]?.[index] ?? 0) < threshold,
          ),
        )
      : [];
    return {
      ...common,
      coverage: { ...coverage, unclassified_units: unclassified.length },
      format_version: 1,
      run_id: provenance.run_id,
      topics,
      score_kind: categories.length ? "cosine_similarity" : assignment ? "assignment" : "mixture",
      unclassified,
      units,
      topic_weights: weights,
      ...(options.timeline
        ? { phases: projectTimelineFixture(units, topics, provenance.run_id) }
        : {}),
      provenance,
      warnings,
      charts: {
        ...Object.fromEntries(
          topics.map((topic) => [`wordcloud:${topic.id}`, themeCloudFixture(topic)]),
        ),
        summary: chart(
          ["topic_id", "label", counted ? "matched_units" : "weighted_units"],
          topics.map((topic) => [
            topic.id,
            topic.label,
            topic.matched_units ?? topic.weighted_units,
          ]),
          {
            type: "bar",
            x: "label",
            y: counted ? "matched_units" : "weighted_units",
            color: "label",
            title: "Themes",
          },
        ),
        timeline: chart(
          ["period", "topic_id", "label", counted ? "matched_units" : "weighted_units"],
          timeline,
          {
            type: categories.length ? "line" : "stacked_area",
            x: "period",
            y: counted ? "matched_units" : "weighted_units",
            color: "label",
            title: "Themes over time",
          },
        ),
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
  if (path === "/api/insights/analysis") {
    const options = parseThemeOptions(request.request);
    if (
      options.action === "clusters" ||
      (options.action === "topics" && !options.controls?.categories.length)
    )
      return {
        status: 400,
        body: {
          error: {
            kind: "usage",
            message:
              "Ad hoc topic and cluster fitting has retired. Open stored topics for a new view.",
          },
        },
      };
    return { status: 200, body: themeFixture(options, now) };
  }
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
  throw new Error("Unsupported saved chart action.");
}
