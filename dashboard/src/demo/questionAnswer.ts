// Made-up answers to a report's own question, in the demo's world: one shaped
// like the real ladder's (notes looked up, grouped, read by a model), and one
// waiting for approval to read chats. Nothing here reads history.
import type { QuestionAnswer, QuestionEstimate } from "../lib/reportDocuments";
import type { Wire } from "../lib/routes";

const scope: Wire["QueryScope"] = {
  agents: null,
  chats: null,
  turns: null,
  start: null,
  end: null,
  projects: null,
  sources: null,
  exclude_subagents: true,
};

function step(
  id: string,
  method: string,
  rung: number,
  extra: Partial<Wire["QuestionStepResult"]> = {},
): Wire["QuestionStepResult"] {
  return {
    id,
    method,
    rung,
    state: "done",
    items: [],
    figures: [],
    truncated: false,
    chats: 0,
    elapsed_ms: 40,
    input_tokens: 0,
    output_tokens: 0,
    ...extra,
  };
}

const item = (handle: string, chat: string, text: string, quote: string): Wire["QuestionItem"] => ({
  handle,
  kind: "friction",
  text,
  quote,
  source_id: "demo-laptop",
  node: "laptop",
  chat_id: chat,
  message_id: `${chat}-m4`,
});

const plan: Wire["QuestionPlan"] = {
  steps: [
    {
      id: "friction",
      need: "moments the work stalled",
      proxy: null,
      method: { kind: "facts", facet: "friction", value: null, words: [], chats_from: null },
    },
    {
      id: "themes",
      need: "the kinds of snag that recur",
      proxy: null,
      method: { kind: "group", of: "friction" },
    },
    {
      id: "reading",
      need: "what the snags have in common",
      proxy: null,
      method: { kind: "read", of: ["friction", "themes"] },
    },
  ],
};

/** The demo's answer to `question`; with `waiting`, the estimate to approve. */
export function demoQuestionAnswer(question: string, waiting = false): QuestionAnswer {
  const found = [
    item(
      "e1",
      "parser-rewrite",
      "CI failed twice on a stale lockfile",
      "the lockfile is stale again",
    ),
    item("e2", "invoice-run", "Tests stalled on a flaky date fixture", "that date test is flaky"),
    item("e3", "release-notes", "The lockfile drifted before the release", "lockfile drifted"),
  ];
  const pending: QuestionEstimate | null = waiting
    ? {
        chats: 6,
        characters: 61_200,
        input_tokens: 21_300,
        output_tokens: 6000,
        cost_usd: 0.03,
        token: "demo-approval",
      }
    : null;
  return {
    question,
    plan,
    scope,
    how: [
      { rung: 1, label: "From notes a model wrote earlier of 3 chats", chats: 3, proxy: false },
      { rung: 2, label: "Clustered from 2 chats", chats: 2, proxy: false },
      waiting
        ? {
            rung: 4,
            label: "Reading chats with a model waits for your approval",
            chats: 6,
            proxy: false,
          }
        : { rung: 3, label: "A model's reading of 3 notes", chats: 0, proxy: false },
    ],
    parts: waiting
      ? []
      : [
          {
            text: "Most stalls came from dependencies drifting: the lockfile went stale before CI runs and again before a release.",
            citations: found
              .filter((entry) => entry.handle !== "e2")
              .map((entry) => ({
                source_id: entry.source_id,
                node: entry.node ?? null,
                chat_id: entry.chat_id ?? null,
                message_id: entry.message_id ?? null,
                quote: entry.quote ?? null,
              })),
            figures: ["f1"],
            rung: 3,
          },
          {
            text: "A flaky date fixture held up the tests once.",
            citations: [
              {
                source_id: "demo-laptop",
                node: "laptop",
                chat_id: "invoice-run",
                message_id: "invoice-run-m4",
                quote: "that date test is flaky",
              },
            ],
            figures: [],
            rung: 1,
          },
        ],
    steps: [
      step("friction", "facts", 1, { items: found, chats: 3 }),
      step("themes", "group", 2, {
        items: found.filter((entry) => entry.handle !== "e2"),
        figures: [
          { handle: "f1", label: "chats in group lockfile, stale", value: 2, unit: "chats" },
        ],
        groups: [{ label: "lockfile, stale", items: ["e1", "e3"], chats: 2, figure: "f1" }],
        chats: 2,
      }),
      step("reading", "read", 3, waiting ? { state: "waiting" } : {}),
    ],
    coverage: [
      { field: "annotations", chats: 9, current: 3, stale: 1, missing: 5, excluded: 0, failed: 0 },
    ],
    unrecorded: waiting
      ? []
      : ["What happened outside the agents' chats, such as reviews in person."],
    pending,
    spend: { input_tokens: 4200, output_tokens: 380, cost_usd: 0.01, requests: 2 },
    elapsed_ms: 2400,
    reused: false,
  };
}
