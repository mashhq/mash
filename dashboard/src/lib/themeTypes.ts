import type { ChartSpec, Scalar } from "./insights";
import type { ProjectTimeline } from "./projectTimeline";
import type { ThemeControls, ThemePresentation } from "./themeControls";
import type { PreparationChanges, ThemeQualification, TopicMerge } from "./themeMetadata";

export interface UnitRef {
  readonly source_id: string;
  readonly chat_id: string;
  readonly turn_id?: string | null;
  /** Set when the unit is a saved memory; chat_id then holds the memory id. */
  readonly memory_id?: string | null;
}
export interface ThemeSelection {
  readonly chats?: readonly UnitRef[] | null;
  readonly turns?: readonly UnitRef[] | null;
  readonly start?: string | null;
  readonly end?: string | null;
  readonly projects?: readonly string[] | null;
  readonly agents?: readonly string[] | null;
  readonly exporters?: readonly string[] | null;
  readonly sources?: readonly string[] | null;
}
export interface ThemeOptions {
  readonly timeline?: {
    readonly interval: "day" | "week" | "month";
    readonly min_share: number;
    readonly min_units: number;
  } | null;
  readonly controls?: ThemeControls;
  readonly embeddings?: { readonly recipe: "configured"; readonly device: "auto" | "cpu" };
  readonly limits?: {
    readonly max_units: number;
    readonly max_text_bytes: number;
    readonly timeout_ms: number;
    readonly max_response_bytes: number;
  };
  readonly action: "preview" | "topics" | "clusters";
  readonly unit: "chat" | "turn";
  readonly text: "user" | "dialogue";
  /** Which inputs become units; absent means chats only. */
  readonly inputs?: "chats" | "memories" | "both";
  readonly selection: ThemeSelection;
  readonly topic_count: number | "auto";
  readonly group_count: "auto" | number;
  readonly seed: number;
  readonly sample_size?: number | null;
  /** The IANA zone theme days and timeline bins are counted in; absent means UTC. */
  readonly time_zone?: string | null;
}
export interface ThemeCoverage {
  readonly acknowledgement_excluded_units: number;
  readonly subagent_excluded_units: number;
  readonly cleaned_empty_units: number;
  readonly focus_excluded_units: number;
  readonly unclassified_units: number;
  readonly selected_units: number;
  readonly empty_units: number;
  readonly eligible_units: number;
  readonly sampled_out_units: number;
  readonly attempted_units: number;
  readonly unusable_units: number;
  readonly analysed_units: number;
  readonly unknown_time_messages: number;
  readonly selected_messages: number;
  readonly memory_units: number;
  readonly memory_evidence_overlap_units: number;
  readonly text_bytes: number;
  readonly sampled: boolean;
}
export interface ThemeSource {
  readonly schema_version: number | null;
  readonly record_revision: string | null;
  readonly id: string;
  readonly node: string;
  readonly revision: number;
  readonly coverage: string;
}
export interface ThemePreview {
  readonly preparation_changes: PreparationChanges;
  readonly kind: "preview";
  readonly source_revision: string;
  readonly unit: "chat" | "turn";
  readonly text: "user" | "dialogue";
  readonly coverage: ThemeCoverage;
  readonly sources: readonly ThemeSource[];
}
export interface ThemeMember {
  readonly project: string | null;
  readonly project_known: boolean;
  readonly context_refs: readonly UnitRef[];
  readonly first_message_id: string | null;
  readonly ref: UnitRef;
  readonly title: string;
  readonly timestamps: readonly number[];
  readonly weight: number | null;
  readonly cluster_id: string | null;
  readonly x: number | null;
  readonly y: number | null;
}
export interface ThemeSummary {
  readonly term_basis: "model" | "merged_stored_terms";
  readonly representative_units?: readonly UnitRef[];
  readonly signature: string | null;
  readonly qualification: ThemeQualification | null;
  readonly id: string;
  readonly label: string;
  readonly keywords: readonly string[];
  readonly terms: readonly { readonly term: string; readonly weight: number }[];
  readonly value: number;
}
export interface ThemeChart {
  readonly provenance: ThemeProvenance | null;
  readonly columns: readonly { readonly name: string; readonly type: string }[];
  readonly rows: readonly (readonly Scalar[])[];
  readonly visualization: ChartSpec | null;
  /**
   * Each row's identity in the chart the service sent, where the dashboard
   * has filtered or rebuilt its rows; otherwise a row's index is its identity.
   */
  readonly row_ids?: readonly number[];
  readonly warnings: readonly string[];
}
export interface ThemeProvenance {
  readonly topic_merges: readonly TopicMerge[];
  readonly input_fingerprint: string | null;
  readonly precision: string;
  readonly presentation: ThemePresentation;
  readonly operation: "topics" | "clusters";
  readonly source_revision: string;
  readonly sources: readonly ThemeSource[];
  readonly executed_at: string;
  readonly run_id: string;
  readonly request: ThemeOptions;
  readonly algorithm: string;
  readonly software: Readonly<Record<string, string>>;
  readonly recipe: string;
  readonly embedding_recipe: string | null;
  readonly embedding_model: string | null;
  readonly device: string;
}
export interface ThemeResult {
  readonly phases?: ProjectTimeline | null;
  readonly timelineUnits?: readonly ThemeMember[];
  readonly acknowledgement_excluded: readonly ThemeMember[];
  readonly projection: {
    readonly method: "pca" | "tsne" | "umap";
    readonly seed: number;
    readonly perplexity: number | null;
    readonly fitted: boolean;
    readonly reason: "insufficient_units" | "insufficient_variation" | null;
  } | null;
  readonly score_kind: "mixture" | "cosine_similarity" | "assignment";
  readonly preparation_changes: PreparationChanges;
  readonly focus_excluded: readonly { readonly member: ThemeMember; readonly similarity: number }[];
  readonly kind: "topics" | "clusters";
  readonly run_id: string;
  readonly unit: "chat" | "turn";
  readonly text: "user" | "dialogue";
  readonly summaries: readonly ThemeSummary[];
  readonly memberships: Readonly<Record<string, readonly ThemeMember[]>>;
  readonly all_memberships: Readonly<Record<string, readonly ThemeMember[]>>;
  readonly ungrouped_count: number;
  readonly coverage: ThemeCoverage;
  readonly provenance: ThemeProvenance;
  readonly warnings: readonly string[];
  readonly charts: Readonly<Record<string, ThemeChart>>;
}
