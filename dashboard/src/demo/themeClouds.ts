import type { VegaChartSpec } from "../lib/vegaChart";

const vocabulary = [
  [
    "tests",
    "reliability",
    "fixtures",
    "assertions",
    "coverage",
    "regression",
    "validation",
    "failures",
    "suite",
    "checks",
    "browser",
    "retry",
  ],
  [
    "schema",
    "migration",
    "database",
    "version",
    "records",
    "sqlite",
    "upgrade",
    "columns",
    "identity",
    "history",
    "tables",
    "storage",
  ],
  [
    "deploy",
    "infrastructure",
    "services",
    "release",
    "server",
    "container",
    "config",
    "restart",
    "build",
    "logs",
    "runtime",
    "health",
  ],
  [
    "design",
    "interface",
    "dashboard",
    "layout",
    "colors",
    "navigation",
    "theme",
    "mobile",
    "buttons",
    "spacing",
    "icons",
    "preview",
  ],
  [
    "search",
    "retrieval",
    "ranking",
    "query",
    "results",
    "vectors",
    "index",
    "tokens",
    "matching",
    "relevance",
    "dialogue",
    "embeddings",
  ],
  [
    "auth",
    "permissions",
    "access",
    "tokens",
    "identity",
    "session",
    "policy",
    "users",
    "login",
    "roles",
    "credentials",
    "scope",
  ],
  [
    "billing",
    "invoices",
    "payments",
    "account",
    "balance",
    "receipt",
    "subscription",
    "currency",
    "plan",
    "usage",
    "customer",
    "pricing",
  ],
  [
    "docs",
    "onboarding",
    "guide",
    "setup",
    "examples",
    "install",
    "reference",
    "commands",
    "tutorial",
    "instructions",
    "readme",
    "help",
  ],
];

/** Synthetic measurements used only by the explicitly labelled demo. */
export function themeTerms(index: number) {
  return (vocabulary[index % vocabulary.length] ?? []).map((term, rank) => ({
    term,
    weight: (12 - rank) ** 1.4 / 300,
  }));
}

export function themeCloudFixture(topic: {
  readonly id: string;
  readonly label: string;
  readonly terms: ReturnType<typeof themeTerms>;
}): Record<string, unknown> {
  const vega: VegaChartSpec = {
    $schema: "https://vega.github.io/schema/vega/v5.json",
    width: 600,
    height: 330,
    signals: [
      { name: "cloudFont", value: "sans-serif" },
      { name: "cloudColor", value: null },
    ],
    data: [
      {
        name: "words",
        values: topic.terms.map(({ term, weight }, __mash_row) => ({
          term,
          weight,
          topic_id: topic.id,
          __mash_row,
        })),
        transform: [
          {
            type: "wordcloud",
            size: [{ signal: "width" }, { signal: "height" }],
            text: { field: "term" },
            font: { signal: "cloudFont" },
            fontWeight: 500,
            fontSize: { field: "weight" },
            fontSizeRange: [12, { signal: "min(64, max(20, min(width / 9, height / 5)))" }],
            rotate: 0,
            padding: 3,
            as: [
              "__mash_x",
              "__mash_y",
              "__mash_font",
              "__mash_size",
              "__mash_style",
              "__mash_weight",
              "__mash_angle",
            ],
          },
        ],
      },
    ],
    scales: [{ name: "theme", type: "ordinal", domain: [topic.id], range: "category" }],
    marks: [
      {
        type: "text",
        from: { data: "words" },
        encode: {
          update: {
            x: { field: "__mash_x" },
            y: { field: "__mash_y" },
            text: { field: "term" },
            font: { field: "__mash_font" },
            fontSize: { field: "__mash_size" },
            fontStyle: { field: "__mash_style" },
            fontWeight: { field: "__mash_weight" },
            angle: { field: "__mash_angle" },
            align: { value: "center" },
            baseline: { value: "alphabetic" },
            fill: { signal: "cloudColor || scale('theme', datum.topic_id)" },
            opacity: { signal: "datum.__mash_row < 3 ? 1 : datum.__mash_row < 10 ? 0.8 : 0.6" },
          },
        },
      },
    ],
  };
  return {
    columns: [
      { name: "topic_id", type: "VARCHAR" },
      { name: "term", type: "VARCHAR" },
      { name: "weight", type: "DOUBLE" },
    ],
    rows: topic.terms.map(({ term, weight }) => [topic.id, term, weight]),
    visualization: { type: "wordcloud", x: "term", y: "weight", title: topic.label },
    vega,
    vega_lite: null,
    warnings: [],
  };
}
