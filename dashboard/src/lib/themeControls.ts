import { list, object, text } from "./insights";

interface ThemeCategory {
  id: string;
  name: string;
  description: string;
  examples: string[];
}
export interface ThemeControls {
  topic_algorithm: "nmf" | "lda";
  cluster_algorithm: "auto" | "hdbscan" | "kmeans";
  min_cluster_size: number | null;
  min_samples: number | null;
  projection: "pca" | "tsne";
  exclude_subagents: boolean;
  exclude_repeated_paragraphs: boolean;
  exclude_runtime_notices: boolean;
  exclude_terms: string[];
  exclude_paths: boolean;
  label_exclude_terms: string[];
  label_exclude_paths: boolean;
  focus: { description: string; min_similarity: number } | null;
  categories: ThemeCategory[];
  category_threshold: number;
  qualification: { min_chats: number; min_days: number; min_projects: number; min_weight: number };
}
export interface ThemePresentation {
  show_ungrouped: boolean;
  show_excluded: boolean;
  labels: { signature: string; label: string }[];
  wordcloud_color_mode: "single" | "multicolor";
  word_colors: { term: string; color: string }[];
}
export function defaultThemeControls(): ThemeControls {
  return {
    topic_algorithm: "nmf",
    cluster_algorithm: "auto",
    min_cluster_size: null,
    min_samples: null,
    projection: "pca",
    exclude_subagents: false,
    exclude_repeated_paragraphs: false,
    exclude_runtime_notices: false,
    exclude_terms: [],
    exclude_paths: false,
    label_exclude_terms: [],
    label_exclude_paths: false,
    focus: null,
    categories: [],
    category_threshold: 0.35,
    qualification: { min_chats: 1, min_days: 0, min_projects: 0, min_weight: 0 },
  };
}
export function defaultThemePresentation(): ThemePresentation {
  return {
    show_ungrouped: true,
    show_excluded: false,
    labels: [],
    wordcloud_color_mode: "single",
    word_colors: [],
  };
}
function choice<T extends string>(value: unknown, values: readonly T[], fallback: T): T {
  if (value === undefined) return fallback;
  const found = values.find((entry) => entry === value);
  if (!found) throw new Error("Mash returned an unsupported analysis setting.");
  return found;
}
function number(
  value: unknown,
  fallback: number,
  min: number,
  max: number,
  integer = true,
): number {
  if (value === undefined) return fallback;
  if (
    typeof value !== "number" ||
    !Number.isFinite(value) ||
    value < min ||
    value > max ||
    (integer && !Number.isInteger(value))
  )
    throw new Error("Mash returned an invalid analysis setting.");
  return value;
}
function flag(value: unknown, fallback = false): boolean {
  if (value === undefined) return fallback;
  if (typeof value !== "boolean") throw new Error("Mash returned an invalid analysis setting.");
  return value;
}
function boundedText(value: unknown, max: number): string {
  const result = text(value);
  if (!result.trim() || Array.from(result).length > max)
    throw new Error("Mash returned an invalid analysis description.");
  return result;
}
function texts(value: unknown, count: number, length: number): string[] {
  const entries = value === undefined ? [] : list(value);
  if (entries.length > count) throw new Error("Mash returned too many analysis settings.");
  return entries.map((entry) => boundedText(entry, length));
}
export function parseThemeControls(value: unknown): ThemeControls {
  if (value === undefined) return defaultThemeControls();
  const row = object(value);
  const qualification = row.qualification === undefined ? {} : object(row.qualification);
  const focus = row.focus == null ? null : object(row.focus);
  const entries = row.categories === undefined ? [] : list(row.categories);
  if (entries.length > 50) throw new Error("Mash returned too many categories.");
  const categories = entries.map((entry) => {
    const category = object(entry);
    const id = boundedText(category.id, 128);
    if (
      Array.from(id).some(
        (character) => character.charCodeAt(0) < 32 || character.charCodeAt(0) === 127,
      )
    )
      throw new Error("Mash returned an invalid category ID.");
    return {
      id,
      name: boundedText(category.name, 200),
      description: boundedText(category.description, 4000),
      examples: texts(category.examples, 20, 2000),
    };
  });
  if (new Set(categories.map((entry) => entry.id)).size !== categories.length)
    throw new Error("Mash returned duplicate category IDs.");
  return {
    topic_algorithm: choice(row.topic_algorithm, ["nmf", "lda"], "nmf"),
    cluster_algorithm: choice(row.cluster_algorithm, ["auto", "hdbscan", "kmeans"], "auto"),
    min_cluster_size:
      row.min_cluster_size == null ? null : number(row.min_cluster_size, 2, 2, 100000),
    min_samples: row.min_samples == null ? null : number(row.min_samples, 1, 1, 100000),
    projection: choice(row.projection, ["pca", "tsne"], "pca"),
    exclude_subagents: flag(row.exclude_subagents),
    exclude_repeated_paragraphs: flag(row.exclude_repeated_paragraphs),
    exclude_runtime_notices: flag(row.exclude_runtime_notices),
    exclude_terms: texts(row.exclude_terms, 100, 200),
    exclude_paths: flag(row.exclude_paths),
    label_exclude_terms: texts(row.label_exclude_terms, 100, 200),
    label_exclude_paths: flag(row.label_exclude_paths),
    focus: focus
      ? {
          description: boundedText(focus.description, 4000),
          min_similarity: number(focus.min_similarity, 0.35, 0, 1, false),
        }
      : null,
    categories,
    category_threshold: number(row.category_threshold, 0.35, 0, 1, false),
    qualification: {
      min_chats: number(qualification.min_chats, 1, 1, 100000),
      min_days: number(qualification.min_days, 0, 0, 100000),
      min_projects: number(qualification.min_projects, 0, 0, 100000),
      min_weight: number(qualification.min_weight, 0, 0, 1, false),
    },
  };
}
export function parseThemePresentation(value: unknown): ThemePresentation {
  if (value === undefined) return defaultThemePresentation();
  const row = object(value);
  const entries = row.labels === undefined ? [] : list(row.labels);
  if (entries.length > 100) throw new Error("Mash returned too many display names.");
  const labels = entries.map((entry) => {
    const label = object(entry);
    return { signature: boundedText(label.signature, 256), label: boundedText(label.label, 200) };
  });
  if (new Set(labels.map((label) => label.signature)).size !== labels.length)
    throw new Error("Mash returned duplicate display names.");
  const colors = row.word_colors === undefined ? [] : list(row.word_colors);
  if (colors.length > 100) throw new Error("Use at most 100 word colors.");
  const wordColors = colors.map((entry) => {
    const word = object(entry);
    const term = boundedText(word.term, 200);
    const color = text(word.color);
    if (color.length !== 7 || !/^#[0-9a-fA-F]{6}$/.test(color))
      throw new Error("Enter a # followed by six hexadecimal digits for the color.");
    return { term, color };
  });
  if (new Set(wordColors.map((word) => word.term)).size !== wordColors.length)
    throw new Error("Each exact word can have only one color.");
  return {
    show_ungrouped: flag(row.show_ungrouped, true),
    show_excluded: flag(row.show_excluded),
    labels,
    wordcloud_color_mode: choice(row.wordcloud_color_mode, ["single", "multicolor"], "single"),
    word_colors: wordColors,
  };
}
