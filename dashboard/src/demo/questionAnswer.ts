// Made-up answers to a report's own question, in the demo's world, shaped
// like the real ladder's: notes counted and grouped, claims extracted and
// combined; a variant waiting for a budget, a saved question run again,
// and an unanswerable one. Nothing here reads history.
import type { QuestionAnswer, QuestionPlan } from "../lib/reportDocuments";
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

const item = (handle: string, chat: string, kind: string, text: string): Wire["QuestionItem"] => ({
  handle,
  kind,
  text,
  quote: text.toLowerCase(),
  source_id: "demo-laptop",
  node: "laptop",
  chat_id: chat,
  message_id: `${chat}-m4`,
});

const slots: Wire["QuestionSlots"] = {
  since: null,
  until: null,
  projects: [],
  agents: [],
  machines: [],
};

export const demoPlan: QuestionPlan = {
  interpretation:
    "Friction moments noted in this period's chats, grouped into the kinds that recur",
  outcome: "answer",
  slots,
  saved: null,
  not_modelled: [],
  subqueries: [],
  reason: null,
  nearest: [],
  steps: [
    {
      id: "friction",
      need: "moments the work stalled",
      proxy: null,
      method: { kind: "facts", facet: "friction", value: null, words: [], chats_from: null },
    },
    {
      id: "kinds",
      need: "the kinds of snag",
      proxy: null,
      method: { kind: "group_and_name", of: "friction" },
    },
    {
      id: "claims",
      need: "what the snags were",
      proxy: null,
      method: { kind: "extract", of: ["friction", "kinds"], focus: "what held the work up" },
    },
  ],
  alternatives: [
    {
      interpretation: "Read the chats themselves for where work stalled, within a budget",
      slots,
      steps: [
        {
          id: "found",
          need: "stalls in the chats",
          proxy: null,
          method: {
            kind: "read_search",
            words: ["stuck", "failed"],
            facets: ["friction"],
            chats_from: null,
            focus: "where the work stalled",
            sample: false,
          },
        },
      ],
    },
  ],
};

export type DemoVariant = "answered" | "waiting" | "saved" | "unanswerable";

function header(variant: DemoVariant): Wire["QuestionHeader"] {
  const waiting = variant === "waiting";
  const pieces: Wire["QuestionPiece"][] = [
    { rung: 1, label: "From notes a model wrote earlier of 3 chats", chats: 3, proxy: false },
    { rung: 2, label: "Clustered from 2 chats", chats: 2, proxy: false },
    waiting
      ? { rung: 4, label: "Reading chats waits for your approval", chats: 0, proxy: false }
      : { rung: 3, label: "A model's reading of 3 notes", chats: 0, proxy: false },
  ];
  if (variant === "saved")
    pieces.unshift({
      rung: 0,
      label: "Saved method (2026-12-02), run now",
      chats: 0,
      proxy: false,
    });
  return {
    interpretation: demoPlan.interpretation,
    state: waiting ? "waiting" : "answered",
    pieces,
    coverage: "Notes cover 4 of 9 chats (1 stale); shares describe the annotated chats only",
    cost: waiting ? null : "3 model requests, 4,580 tokens, under one cent",
    estimate: waiting
      ? "Estimated 96,000 tokens (about US$0.03), at most 362,000 (about US$0.13), planning included"
      : "Estimated 5,100 tokens (under one cent), at most 21,000 (about US$0.02), planning included",
    saved:
      variant === "saved"
        ? {
            id: "a".repeat(32),
            phrasing: "Where did I get stuck this month?",
            saved_at: "2026-12-02T09:00:00Z",
          }
        : null,
    not_modelled: [],
  };
}

function unanswerable(question: string): QuestionAnswer {
  return {
    question,
    header: {
      ...header("answered"),
      state: "unanswerable",
      interpretation: "A comparison of you with other people",
      pieces: [],
      coverage: null,
      cost: "1 model request, 900 tokens, under one cent",
      estimate: null,
    },
    plan: {
      ...demoPlan,
      outcome: "unanswerable",
      steps: [],
      alternatives: [],
      reason: "Mash records only your own chats, and never scores or compares people.",
      nearest: ["Where did I get stuck this month?", "What tech stacks do I lean towards?"],
    },
    scope,
    parts: [],
    steps: [],
    coverage: [],
    unrecorded: [],
    offer_save: false,
    spend: {
      input_tokens: 800,
      output_tokens: 100,
      cost_usd: 0.001,
      requests: 1,
      plan_corrected: false,
      over_estimate: false,
    },
    elapsed_ms: 900,
  };
}

/** The demo's answer to `question`, in one of its variants. */
export function demoQuestionAnswer(
  question: string,
  variant: DemoVariant = "answered",
): QuestionAnswer {
  if (variant === "unanswerable") return unanswerable(question);
  const found = [
    item("e1", "parser-rewrite", "friction", "CI failed twice on a stale lockfile"),
    item("e2", "invoice-run", "friction", "Tests stalled on a flaky date fixture"),
    item("e3", "release-notes", "friction", "The lockfile drifted before the release"),
  ];
  const claim: Wire["QuestionItem"] = {
    ...item(
      "e4",
      "parser-rewrite",
      "claim",
      "The lockfile went stale before CI runs and before a release",
    ),
    cites: ["e1", "e3"],
  };
  const waiting = variant === "waiting";
  const cite = (entry: Wire["QuestionItem"]): Wire["QuestionCitation"] => ({
    source_id: entry.source_id,
    node: entry.node ?? null,
    chat_id: entry.chat_id ?? null,
    message_id: entry.message_id ?? null,
    quote: entry.quote ?? null,
  });
  return {
    question,
    header: header(variant),
    plan: demoPlan,
    scope,
    parts: waiting
      ? []
      : [
          {
            text: "Most stalls came from dependencies drifting: the lockfile went stale before CI runs and again before a release.",
            citations: [
              cite(found[0] as Wire["QuestionItem"]),
              cite(found[2] as Wire["QuestionItem"]),
            ],
            figures: ["f1"],
            rung: 3,
          },
          {
            text: "A flaky date fixture held up the tests once.",
            citations: [cite(found[1] as Wire["QuestionItem"])],
            figures: [],
            rung: 1,
          },
        ],
    steps: [
      step("friction", "facts", 1, { items: found, chats: 3 }),
      step("kinds", "group_and_name", 2, {
        items: [found[0], found[2]] as Wire["QuestionItem"][],
        figures: [
          { handle: "f1", label: "chats in group lockfile, stale", value: 2, unit: "chats" },
        ],
        groups: [{ label: "lockfile, stale", items: ["e1", "e3"], chats: 2, figure: "f1" }],
        chats: 2,
      }),
      step("claims", "extract", 3, waiting ? { state: "waiting" } : { items: [claim], chats: 1 }),
    ],
    coverage: [
      { field: "annotations", chats: 9, current: 3, stale: 1, missing: 5, excluded: 0, failed: 0 },
    ],
    unrecorded: waiting
      ? []
      : ["What happened outside the agents' chats, such as reviews in person."],
    pending: waiting
      ? {
          candidates: 230,
          candidate_chats: 61,
          seeds: ["notes", "search", "topics"],
          chapters: 24,
          likely_tokens: 84_000,
          max_tokens: 340_000,
          likely_cost_usd: 0.03,
          max_cost_usd: 0.12,
          token: "demo-approval",
        }
      : null,
    annotate: waiting
      ? null
      : { chats: [{ node: "laptop", chat_id: "invoice-run" }], cost_usd: 0.02, tokens: 12_000 },
    offer_save: variant === "answered",
    estimate: {
      planning_tokens: 1_200,
      likely_tokens: waiting ? 96_000 : 5_100,
      max_tokens: waiting ? 362_000 : 21_000,
      likely_cost_usd: waiting ? 0.03 : 0.002,
      max_cost_usd: waiting ? 0.13 : 0.02,
      margin_percent: 20,
    },
    spend: {
      input_tokens: 4200,
      output_tokens: 380,
      cost_usd: 0.004,
      requests: 3,
      plan_corrected: false,
      over_estimate: false,
    },
    elapsed_ms: 2400,
  };
}
