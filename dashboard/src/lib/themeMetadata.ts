import { list, object } from "./insights";

export interface ThemeQualification {
  readonly status: "qualified" | "excluded";
  readonly chats: number;
  readonly days: number;
  readonly projects: number;
  readonly units: number;
  readonly threshold: number;
  readonly reasons: readonly ("min_chats" | "min_days" | "min_projects")[];
}
export interface PreparationChanges {
  readonly removed_paths: number;
  readonly removed_terms: number;
  readonly repeated_paragraphs: number;
  readonly runtime_notices: number;
  readonly affected_units: number;
}
function count(value: unknown): number {
  if (typeof value !== "number" || !Number.isSafeInteger(value) || value < 0)
    throw new Error("Mash returned an invalid analysis count.");
  return value;
}
export function parsePreparation(value: unknown): PreparationChanges {
  const row = value === undefined ? {} : object(value);
  return {
    removed_paths: count(row.removed_paths ?? 0),
    removed_terms: count(row.removed_terms ?? 0),
    repeated_paragraphs: count(row.repeated_paragraphs ?? 0),
    runtime_notices: count(row.runtime_notices === undefined ? 0 : row.runtime_notices),
    affected_units: count(row.affected_units ?? 0),
  };
}
export function parseQualification(value: unknown): ThemeQualification | null {
  if (value == null) return null;
  const row = object(value);
  if (row.status !== "qualified" && row.status !== "excluded")
    throw new Error("Mash returned an invalid qualification status.");
  if (
    typeof row.threshold !== "number" ||
    !Number.isFinite(row.threshold) ||
    row.threshold < 0 ||
    row.threshold > 1
  )
    throw new Error("Mash returned an invalid association threshold.");
  return {
    status: row.status,
    chats: count(row.chats),
    days: count(row.days),
    projects: count(row.projects),
    units: count(row.units),
    threshold: row.threshold,
    reasons: list(row.reasons).map((reason) => {
      if (reason !== "min_chats" && reason !== "min_days" && reason !== "min_projects")
        throw new Error("Mash returned an invalid qualification reason.");
      return reason;
    }),
  };
}
