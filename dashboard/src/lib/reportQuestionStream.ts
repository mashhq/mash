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

function citation(value: unknown): boolean {
  return (
    object(value) &&
    text(value.handle) &&
    ["source_id", "chat_id", "message_id", "node", "record_id"].every((key) =>
      optional(value[key], text),
    )
  );
}

function lookup(value: unknown): boolean {
  if (!object(value) || !text(value.handle) || !object(value.result)) return false;
  const { kind, data } = value.result;
  if (!object(data) || typeof data.truncated !== "boolean") return false;
  if (kind === "dialogue") return Array.isArray(data.messages);
  if (kind === "evidence")
    return (
      Array.isArray(data.items) &&
      list(
        data.figures,
        (figure) =>
          object(figure) &&
          text(figure.handle) &&
          text(figure.label) &&
          number(figure.value) &&
          text(figure.unit),
      ) &&
      list(
        data.coverage,
        (coverage) =>
          object(coverage) &&
          text(coverage.field) &&
          ["current", "stale", "missing"].every((key) => number(coverage[key])),
      )
    );
  if (kind === "query")
    return (
      object(data.provenance) &&
      text(data.provenance.sql) &&
      list(data.columns, (column) => object(column) && text(column.name)) &&
      list(data.rows, (row) =>
        list(
          row,
          (cell) => cell == null || text(cell) || number(cell) || typeof cell === "boolean",
        ),
      )
    );
  return false;
}

/** Validate every field rendered from the streamed answer. */
function completed(value: unknown): ReportQuestion {
  if (!object(value) || !Number.isSafeInteger(value.revision) || !object(value.answer))
    throw new Error("Mash sent an invalid completed answer.");
  const answer = value.answer;
  const spend = answer.spend;
  if (
    !text(answer.question) ||
    !["answered", "clarify", "unanswerable"].includes(String(answer.state)) ||
    !object(answer.scope) ||
    !list(
      answer.parts,
      (part) => object(part) && text(part.text) && list(part.citations, citation),
    ) ||
    !list(answer.lookups, lookup) ||
    !strings(answer.limitations) ||
    !object(spend) ||
    !number(spend.requests) ||
    !["input_tokens", "output_tokens", "cost_usd"].every((key) => optional(spend[key], number)) ||
    !number(answer.elapsed_ms)
  )
    throw new Error("Mash sent an invalid completed answer.");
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
