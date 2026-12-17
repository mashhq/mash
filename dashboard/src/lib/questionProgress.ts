import type { Wire } from "./routes";

export type QuestionProgress = Wire["DirectQuestionProgress"];

/** Current activity only; no predicted steps or provisional answer text. */
export function parseQuestionProgress(value: unknown): QuestionProgress | undefined {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return undefined;
  const snapshot = value as Record<string, unknown>;
  if (
    (snapshot.phase !== "looking" && snapshot.phase !== "answering") ||
    typeof snapshot.lookups !== "number" ||
    !Number.isSafeInteger(snapshot.lookups) ||
    snapshot.lookups < 0 ||
    snapshot.lookups > 12
  )
    return undefined;
  return { phase: snapshot.phase, lookups: snapshot.lookups };
}
