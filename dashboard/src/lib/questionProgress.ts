import type { Wire } from "./routes";

/** Only the fields the browser renders; estimates stay in the final header. */
export type QuestionProgress = Pick<
  Wire["QuestionProgress"],
  "phase" | "interpretation" | "steps" | "parts"
>;

function object(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function strings(value: unknown): value is string[] {
  return Array.isArray(value) && value.every((item) => typeof item === "string");
}

function citation(value: unknown): value is Wire["QuestionCitation"] {
  return (
    object(value) &&
    typeof value.source_id === "string" &&
    ["chat_id", "message_id", "node", "quote", "record_id"].every(
      (key) => value[key] == null || typeof value[key] === "string",
    )
  );
}

function part(value: unknown): value is Wire["QuestionPart"] {
  return (
    object(value) &&
    typeof value.text === "string" &&
    typeof value.rung === "number" &&
    Number.isInteger(value.rung) &&
    value.rung >= 0 &&
    value.rung <= 4 &&
    strings(value.figures) &&
    Array.isArray(value.citations) &&
    value.citations.every(citation)
  );
}

function step(value: unknown): value is Wire["QuestionStepProgress"] {
  if (!object(value) || typeof value.id !== "string" || typeof value.method !== "string")
    return false;
  const state = value.state;
  if (!object(state)) return false;
  return (
    state.state === "queued" ||
    state.state === "running" ||
    (state.state === "finished" &&
      typeof state.result === "string" &&
      ["done", "failed", "waiting", "yours", "skipped"].includes(state.result))
  );
}

/** A replacement snapshot, never an append to a preceding draft. */
export function parseQuestionProgress(value: unknown): QuestionProgress | undefined {
  if (!object(value) || typeof value.interpretation !== "string") return undefined;
  const phase = value.phase;
  if (
    phase !== "planning" &&
    phase !== "running" &&
    phase !== "writing" &&
    phase !== "finished" &&
    phase !== "failed"
  )
    return undefined;
  if (
    !Array.isArray(value.steps) ||
    !value.steps.every(step) ||
    !Array.isArray(value.parts) ||
    value.parts.length > 8 ||
    !value.parts.every(part)
  )
    return undefined;
  if (new Set(value.steps.map((item) => item.id)).size !== value.steps.length) return undefined;
  return {
    phase,
    interpretation: value.interpretation,
    steps: value.steps,
    parts: phase === "failed" ? [] : value.parts,
  };
}
