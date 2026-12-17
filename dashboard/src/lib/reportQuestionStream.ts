import { answerStream } from "./answerStream";
import { insightResponse } from "./insights";
import { parseQuestionProgress, type QuestionProgress } from "./questionProgress";
import type { ReportQuestion } from "./reportDocuments";
import type { Wire } from "./routes";

function object(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

const text = (value: unknown) => typeof value === "string";
const number = (value: unknown) => typeof value === "number" && Number.isFinite(value);
const optional = (value: unknown, valid: (value: unknown) => boolean) =>
  value == null || valid(value);
const list = (value: unknown, valid: (value: unknown) => boolean) =>
  Array.isArray(value) && value.every(valid);
const strings = (value: unknown) => list(value, text);

function header(value: unknown): boolean {
  return (
    object(value) &&
    text(value.interpretation) &&
    ["answered", "waiting", "clarify", "unanswerable"].includes(String(value.state)) &&
    strings(value.not_modelled) &&
    ["cost", "coverage", "estimate"].every((key) => optional(value[key], text)) &&
    list(
      value.pieces,
      (piece) =>
        object(piece) &&
        text(piece.label) &&
        number(piece.rung) &&
        typeof piece.proxy === "boolean",
    ) &&
    optional(value.saved, (saved) => object(saved) && text(saved.phrasing))
  );
}

function step(value: unknown): boolean {
  return (
    object(value) &&
    text(value.id) &&
    text(value.method) &&
    ["done", "failed", "waiting", "yours", "skipped"].includes(String(value.state)) &&
    Array.isArray(value.items) &&
    Array.isArray(value.figures) &&
    number(value.chats) &&
    typeof value.truncated === "boolean" &&
    ["proxy", "reason", "sql"].every((key) => optional(value[key], text)) &&
    optional(
      value.search,
      (search) =>
        object(search) &&
        text(search.stopped) &&
        ["tested", "candidates", "relevant", "relevant_chats", "read"].every((key) =>
          number(search[key]),
        ),
    )
  );
}

function budget(value: unknown): boolean {
  return (
    object(value) &&
    text(value.token) &&
    strings(value.seeds) &&
    ["candidates", "candidate_chats", "chapters", "likely_tokens", "max_tokens"].every((key) =>
      number(value[key]),
    ) &&
    ["likely_cost_usd", "max_cost_usd"].every((key) => optional(value[key], number))
  );
}

/** Validate the envelope and fields used by the renderer. The kept plan and
 * unused evidence remain the server's contract, revalidated there on save. */
function completed(value: unknown): ReportQuestion {
  if (!object(value) || !Number.isSafeInteger(value.revision) || !object(value.answer))
    throw new Error("Mash sent an invalid completed answer.");
  const answer = value.answer;
  if (
    !object(answer.header) ||
    !header(answer.header) ||
    !object(answer.plan) ||
    !list(answer.steps, step) ||
    typeof answer.offer_save !== "boolean" ||
    !optional(answer.pending, budget) ||
    !optional(
      answer.annotate,
      (offer) =>
        object(offer) &&
        optional(offer.cost_usd, number) &&
        list(
          offer.chats,
          (chat) => object(chat) && text(chat.chat_id) && optional(chat.node, text),
        ),
    ) ||
    !Array.isArray(answer.unrecorded) ||
    !answer.unrecorded.every((item) => typeof item === "string") ||
    !parseQuestionProgress({
      phase: "finished",
      interpretation: answer.header.interpretation,
      steps: [],
      parts: answer.parts,
    }) ||
    !Array.isArray(answer.header.pieces) ||
    !Array.isArray(answer.header.not_modelled) ||
    !strings(answer.plan.nearest) ||
    !optional(answer.plan.reason, text) ||
    !list(
      answer.plan.alternatives,
      (alternative) => object(alternative) && text(alternative.interpretation),
    )
  )
    throw new Error("Mash sent an invalid completed answer.");
  // Remaining plan/evidence fields keep the same generated contract as the
  // JSON route; the service revalidates the plan on save or re-ask.
  return value as ReportQuestion;
}

/** One explicit attempt; progress is replaceable and only done is cacheable. */
export async function reportQuestionStream(
  body: Wire["ReportQuestionRequest"],
  signal: AbortSignal,
  progress: (value: QuestionProgress) => void,
): Promise<ReportQuestion> {
  const bounded = AbortSignal.any([signal, AbortSignal.timeout(360_000)]);
  const response = await insightResponse(
    "documents/question/stream",
    bounded,
    body,
    "POST",
    360_000,
  );
  if (!response.body) throw new Error("Mash returned no answer stream.");
  let answer: ReportQuestion | undefined;
  await answerStream(response.body, bounded, (data) => {
    const event: unknown = JSON.parse(data);
    if (!object(event)) throw new Error("Mash sent an invalid answer event.");
    switch (event.type) {
      case "progress": {
        const snapshot = parseQuestionProgress(event.snapshot);
        if (!snapshot) throw new Error("Mash sent invalid question progress.");
        progress(snapshot);
        return false;
      }
      case "done":
        answer = completed(event.answered);
        return true;
      case "failed":
        throw new Error(
          typeof event.message === "string" ? event.message : "The question could not be answered.",
        );
      default:
        throw new Error("Mash sent an unknown answer event.");
    }
  });
  if (!answer) throw new Error("The connection closed before the answer finished.");
  return answer;
}
