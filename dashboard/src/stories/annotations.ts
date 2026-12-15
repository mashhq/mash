// Made-up annotations, estimates and runs for stories, in the demo's world
// (the sign-in chat of the storefront). A story never shows real chats.
import type { Annotation, Estimate, Run } from "../lib/annotations";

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
    annotator_version: 1,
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
