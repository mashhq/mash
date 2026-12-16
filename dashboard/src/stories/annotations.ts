// Made-up annotations, estimates and runs for stories, in the demo's world
// (the sign-in chat of the storefront). A story never shows real chats.
import type { Annotation, ChatSubject, ChatTopic, Estimate, Run } from "../lib/annotations";
import type { Background } from "../lib/background";

/** What annotating a month of chats would send. */
export function storyEstimate(change: Partial<Estimate> = {}): Estimate {
  return {
    token: "story",
    annotator: "chat_facets",
    annotator_version: 1,
    model: "example/small-model",
    service: "models.example.com",
    selected: 46,
    to_annotate: 38,
    current: 5,
    failed_before: 0,
    excluded: 3,
    input_tokens: 412_000,
    output_tokens: 34_200,
    chapters: 96,
    chapters_kept: 0,
    note_input_tokens: 371_000,
    note_output_tokens: 48_000,
    cost_usd: 0.31,
    run_limit: 200,
    month_limit: null,
    month_used: 0,
    ...change,
  };
}

/** A run, by default halfway through. */
export function storyRun(change: Partial<Run> = {}): Run {
  return {
    id: "story-run",
    state: "running",
    annotator: "chat_facets",
    annotator_version: 1,
    model: "example/small-model",
    service: "models.example.com",
    started_at: Date.UTC(2026, 11, 9, 13, 20),
    finished_at: null,
    planned: 41,
    done: 18,
    failed: 1,
    excluded: 3,
    chapters_planned: 96,
    chapters_done: 41,
    estimated_input_tokens: 412_000,
    estimated_output_tokens: 34_200,
    estimated_cost_usd: 0.31,
    input_tokens: 196_000,
    output_tokens: 15_800,
    cost_usd: null,
    message: null,
    requests: 59,
    reasoning_tokens: 0,
    cost_estimated: true,
    ...change,
  };
}

/** The notes on the sign-in chat. */
export function storyAnnotation(change: Partial<Annotation> = {}): Annotation {
  const cite = (message_id: string, statement: string, quote: string) => ({
    message_id,
    statement,
    quote,
  });
  return {
    annotator: "chat_facets",
    annotator_version: 2,
    model: "example/small-model",
    state: "current",
    written_at: Date.UTC(2026, 11, 9, 15, 2),
    source: "model",
    revision: "story-revision",
    facts: [
      {
        claim: { facet: "goal", category: "fix_bug" },
        ...cite(
          "sign-in-1",
          "Sam asked to stop sign-in tokens expiring early on mobile.",
          "tokens expire",
        ),
      },
      {
        claim: { facet: "outcome", value: "done" },
        ...cite(
          "sign-in-9",
          "The refresh fix shipped with a test for the clock skew.",
          "tests pass",
        ),
      },
      {
        claim: { facet: "friction" },
        ...cite(
          "sign-in-5",
          "The first fix refreshed too often and was undone.",
          "refreshes on every request",
        ),
      },
      {
        claim: { facet: "choice", kind: "technology", subject: "jose" },
        ...cite("sign-in-3", "Sam chose the jose library over a hand-written check.", "use jose"),
      },
      {
        claim: { facet: "choice", kind: "process", subject: "Test before merge" },
        ...cite("sign-in-7", "Sam asked for a failing test before the fix.", "failing test first"),
      },
      {
        claim: { facet: "topic", phrase: "mobile sign-in tokens" },
        ...cite("sign-in-1", "mobile sign-in tokens", "tokens expire"),
      },
      {
        claim: { facet: "topic", phrase: "clock skew tests" },
        ...cite("sign-in-9", "clock skew tests", "tests pass"),
      },
    ],
    ...change,
  };
}

/** Background annotation as the service reports it: working, by default. */
export function storyBackground(change: Partial<Background> = {}): Background {
  return {
    state: "working",
    service: "openrouter.ai",
    model: "example/fast-model",
    annotator_version: 2,
    idle_minutes: 60,
    approved: {
      annotator_version: 2,
      model: "example/fast-model",
      prompt_digest: "d".repeat(64),
      at: Date.UTC(2026, 11, 1, 9),
    },
    sending: [
      {
        node_id: "laptop",
        chat_id: "invoice-run",
        title: "Fix the invoice export",
        since: Date.UTC(2026, 11, 9, 13, 40),
      },
    ],
    ready: 14,
    active: 3,
    today: {
      input_tokens: 41_200,
      output_tokens: 6_100,
      cost_usd: 0.03,
      cost_estimated: false,
      limit: 200_000,
      cost_limit_usd: 0.5,
    },
    month: {
      input_tokens: 612_000,
      output_tokens: 88_000,
      cost_usd: 0.41,
      cost_estimated: false,
      limit: 2_000_000,
    },
    exclusions: [
      { kind: "project", value: "github.com/example/private", label: "private" },
      { kind: "agent", value: "cursor" },
    ],
    ...change,
  };
}

/** Where the sign-in chat's topic phrases were grouped: one under two
 * levels, the other still waiting to be placed. */
export function storyChatTopics(): ChatTopic[] {
  return [
    {
      phrase: "mobile sign-in tokens",
      path: [
        { id: "a1b2c3d4e5f60718", level: 1, title: "Storefront accounts" },
        { id: "0f1e2d3c4b5a6978", level: 0, title: "Session token expiry" },
      ],
    },
    { phrase: "clock skew tests" },
  ];
}

/** The subject the sign-in chat's library choice was merged into. */
export function storyChatSubjects(): ChatSubject[] {
  return [{ variant: "jose", id: "5e6f7a8b9c0d1e2f", title: "jose JWT library" }];
}
