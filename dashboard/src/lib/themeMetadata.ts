import { list, object, text } from "./insights";

export interface ThemeQualification {
  readonly status: "qualified" | "excluded";
  readonly chats: number;
  readonly days: number;
  readonly projects: number;
  readonly projects_complete: boolean;
  readonly units: number;
  readonly threshold: number;
  readonly reasons: readonly ("min_units" | "min_chats" | "min_days" | "min_projects")[];
}
export interface PreparationChanges {
  readonly removed_paths: number;
  readonly removed_terms: number;
  readonly repeated_paragraphs: number;
  readonly runtime_notices: number;
  readonly affected_units: number;
  readonly acknowledgement_messages: number;
  readonly contextualized_units: number;
  readonly context_unavailable_units: number;
}
export interface TopicMerge {
  readonly parent_run_id: string;
  readonly topic_ids: readonly string[];
  readonly merged_topic_id: string;
  readonly label: string;
  readonly score_aggregation: "sum" | "maximum";
  readonly term_aggregation: "support_weighted_stored_terms";
}
export function parseTopicMerges(value: unknown): readonly TopicMerge[] {
  return list(value === undefined ? [] : value).map((entry) => {
    const row = object(entry);
    if (row.score_aggregation !== "sum" && row.score_aggregation !== "maximum")
      throw new Error("Mash returned an unsupported topic merge score.");
    if (
      row.term_aggregation !== undefined &&
      row.term_aggregation !== "support_weighted_stored_terms"
    )
      throw new Error("Mash returned an unsupported topic merge term aggregation.");
    return {
      parent_run_id: text(row.parent_run_id),
      topic_ids: list(row.topic_ids).map(text),
      merged_topic_id: text(row.merged_topic_id),
      label: text(row.label),
      score_aggregation: row.score_aggregation,
      term_aggregation: "support_weighted_stored_terms",
    };
  });
}
export function parseTermBasis(value: unknown): "model" | "merged_stored_terms" {
  if (value === undefined) return "model";
  if (value !== "model" && value !== "merged_stored_terms")
    throw new Error("Mash returned an unsupported topic term basis.");
  return value;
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
    acknowledgement_messages: count(
      row.acknowledgement_messages === undefined ? 0 : row.acknowledgement_messages,
    ),
    contextualized_units: count(
      row.contextualized_units === undefined ? 0 : row.contextualized_units,
    ),
    context_unavailable_units: count(
      row.context_unavailable_units === undefined ? 0 : row.context_unavailable_units,
    ),
  };
}
export function parseQualification(value: unknown): ThemeQualification | null {
  if (value == null) return null;
  const row = object(value);
  if (row.status !== "qualified" && row.status !== "excluded")
    throw new Error("Mash returned an invalid qualification status.");
  if (row.projects_complete !== undefined && typeof row.projects_complete !== "boolean")
    throw new Error("Mash returned an invalid project coverage flag.");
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
    projects_complete: row.projects_complete === undefined ? true : row.projects_complete,
    units: count(row.units),
    threshold: row.threshold,
    reasons: list(row.reasons).map((reason) => {
      if (
        reason !== "min_units" &&
        reason !== "min_chats" &&
        reason !== "min_days" &&
        reason !== "min_projects"
      )
        throw new Error("Mash returned an invalid qualification reason.");
      return reason;
    }),
  };
}
