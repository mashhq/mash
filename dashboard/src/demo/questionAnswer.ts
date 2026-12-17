// Synthetic direct-tool answers. This demo never reads history.
import type { QuestionAnswer } from "../lib/reportDocuments";
import type { Wire } from "../lib/routes";

export type DemoVariant = "answered" | "clarify" | "unanswerable";

const item = (handle: string, chat: string, text: string): Wire["QuestionItem"] => ({
  handle,
  kind: "friction",
  text,
  source_id: "demo-laptop",
  node: "laptop",
  chat_id: chat,
  message_id: `${chat}-m4`,
});

export function demoQuestionAnswer(
  question: string,
  variant: DemoVariant = "answered",
): QuestionAnswer {
  const found = [
    item("e1", "parser-rewrite", "CI failed twice on a stale lockfile."),
    item("e2", "invoice-run", "Tests stalled on a flaky date fixture."),
  ];
  return {
    question,
    state: variant,
    scope: {
      exclude_subagents: true,
      agents: null,
      chats: null,
      turns: null,
      start: null,
      end: null,
      projects: null,
      sources: null,
    },
    parts:
      variant === "answered"
        ? found.map((entry) => ({
            text: entry.text,
            citations: [
              {
                handle: `r1/${entry.handle}`,
                source_id: entry.source_id,
                node: entry.node ?? null,
                chat_id: entry.chat_id ?? null,
                message_id: entry.message_id ?? null,
                record_id: null,
              },
            ],
          }))
        : [
            {
              text:
                variant === "clarify"
                  ? "Which project would you like to examine?"
                  : "These chats do not record time spent in meetings.",
              citations: [],
            },
          ],
    lookups:
      variant === "answered"
        ? [
            {
              handle: "r1",
              result: {
                kind: "evidence",
                data: {
                  items: found,
                  figures: [],
                  truncated: false,
                  revision: "demo-revision",
                  coverage: [
                    {
                      field: "annotations",
                      chats: 9,
                      current: 3,
                      stale: 1,
                      missing: 5,
                      excluded: 0,
                      failed: 0,
                    },
                  ],
                },
              },
            },
          ]
        : [],
    limitations:
      variant === "answered"
        ? [
            "Notes cover four of nine chats; one is stale. These examples do not describe all your work.",
          ]
        : [],
    spend: {
      requests: variant === "answered" ? 2 : 1,
      input_tokens: 1200,
      output_tokens: 180,
      cost_usd: 0.002,
    },
    elapsed_ms: 2400,
  };
}
