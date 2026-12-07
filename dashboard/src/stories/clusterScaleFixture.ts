import { themeFixture } from "../demo/themes";
import { list, object } from "../lib/insights";
import { defaultThemeOptions } from "../lib/themeScope";

const topics = [
  ["tests · reliability", "flaky test", "test suite", "regression", "CI run"],
  ["schema · migration", "migration", "schema change", "index rebuild", "backfill"],
  ["deploy · infrastructure", "deploy", "rollout", "service unit", "release build"],
  ["design · interface", "dashboard layout", "settings page", "empty state", "theme tokens"],
  ["search · retrieval", "search ranking", "reranker", "query filter", "result snippet"],
  ["auth · permissions", "sign-in", "token check", "access rule", "session expiry"],
  ["billing · invoices", "invoice export", "billing report", "usage total", "plan change"],
  ["docs · onboarding", "setup guide", "README", "first-run steps", "tool reference"],
  ["sync · publication", "shared index", "publication retry", "revision guard", "tombstone"],
  ["parsing · adapters", "history adapter", "transcript parser", "message identity", "branch"],
  ["performance · profiling", "slow query", "memory use", "cold start", "batch size"],
  ["packaging · updates", "installer", "update channel", "signing key", "bundle size"],
] as const;
const verbs = ["Fix the", "Review the", "Plan the", "Explain the", "Tidy the", "Measure the"];
const projects = ["atlas", "harbor", "lantern", "orchard", "quill"];

/** A repeatable stream of numbers in [0, 1) (mulberry32). */
function random(seed: number): () => number {
  let state = seed;
  return () => {
    state = (state + 0x6d2b79f5) | 0;
    let value = Math.imul(state ^ (state >>> 15), 1 | state);
    value = (value + Math.imul(value ^ (value >>> 7), 61 | value)) ^ value;
    return ((value ^ (value >>> 14)) >>> 0) / 4294967296;
  };
}

/**
 * A made-up cluster result of `count` chats in uneven groups, as the server
 * returns one: every chat in the membership, and map charts that hold only
 * the first 2,000 of them.
 */
export function clusterScaleFixture(now: number, count: number): Record<string, unknown> {
  const base = themeFixture({ ...defaultThemeOptions("clusters"), selection: {} }, now);
  const source = String(object(list(object(base.provenance).sources)[0]).id);
  const next = random(count);
  const normal = () => Math.sqrt(-2 * Math.log(1 - next())) * Math.cos(2 * Math.PI * next());
  const centres = topics.map((_, index) => ({
    x: Math.cos(index * 2.4) * (4 + index * 1.3),
    y: Math.sin(index * 2.4) * (4 + index * 1.3),
    spread: 0.7 + (index % 4) * 0.35,
  }));
  // Earlier topics are larger, as real histories are uneven.
  const weights = topics.map((_, index) => 1 / (index + 1.5));
  const total = weights.reduce((sum, weight) => sum + weight, 0);
  const membership = Array.from({ length: count }, (_, index) => {
    const ungrouped = next() < 0.04;
    let pick = next() * total;
    const group = ungrouped
      ? -1
      : Math.max(
          0,
          weights.findIndex((weight) => {
            pick -= weight;
            return pick <= 0;
          }),
        );
    const topic = topics[Math.max(0, group)] ?? topics[0];
    const centre = centres[group];
    return {
      ref: { source_id: source, chat_id: `made-up-${index}`, turn_id: null },
      title: `${verbs[index % verbs.length]} ${topic[1 + (index % 4)]} in ${projects[index % projects.length]} (${index + 1})`,
      timestamps: [now - (index % 90) * 86_400_000],
      first_message_id: null,
      project: `/home/demo/projects/${projects[index % projects.length]}`,
      project_known: true,
      weight: null,
      cluster_id: group < 0 ? null : `group-${group}`,
      x: centre ? centre.x + normal() * centre.spread : normal() * 9,
      y: centre ? centre.y + normal() * centre.spread : normal() * 9,
    };
  });
  const clusters = topics
    .map((topic, index) => ({
      id: `group-${index}`,
      signature: `made-up-${index}`,
      label: topic[0],
      keywords: topic[0].split(" · "),
      unit_count: membership.filter((member) => member.cluster_id === `group-${index}`).length,
    }))
    .filter((group) => group.unit_count > 0);
  const labels = new Map(clusters.map((group) => [group.id, group.label]));
  const map = object(object(base.charts).map);
  const rows = membership
    .slice(0, 2000)
    .map((member) => [
      member.x,
      member.y,
      member.cluster_id,
      labels.get(member.cluster_id ?? "") ?? "Ungrouped",
      member.ref.source_id,
      member.ref.chat_id,
      null,
      member.title,
    ]);
  const names = list(map.columns).map((column) => String(object(column).name));
  return {
    ...base,
    coverage: {
      ...object(base.coverage),
      selected_units: count,
      eligible_units: count,
      attempted_units: count,
      analysed_units: count,
    },
    clusters,
    membership,
    ungrouped_count: membership.filter((member) => member.cluster_id === null).length,
    charts: {
      map: {
        ...map,
        rows,
        vega_lite: {
          ...object(map.vega_lite),
          data: {
            values: rows.map((row, __mash_row) => ({
              ...Object.fromEntries(names.map((name, index) => [name, row[index]])),
              __mash_row,
            })),
          },
        },
      },
    },
  };
}
