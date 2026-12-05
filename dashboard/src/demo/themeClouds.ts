import { wordcloudSpec } from "../lib/wordcloud";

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
  const vega = wordcloudSpec({
    usermeta: { "mash.x": "term", "mash.y": "weight" },
    data: [
      {
        name: "words",
        values: topic.terms.map(({ term, weight }, __mash_row) => ({
          term,
          weight,
          topic_id: topic.id,
          __mash_row,
        })),
      },
    ],
    marks: [{ type: "text" }],
  });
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
