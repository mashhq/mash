import type { StoredTopic } from "./storedTopics";

export const layoutParameters = {
  version: "umap-js@1.4.0",
  seed: 37491,
  epochs: 200,
  neighbors: 15,
  minDist: 0.1,
} as const;
export interface LayoutInput {
  readonly key: string;
  readonly topics: readonly StoredTopic[];
}
export interface LayoutPoint {
  readonly id: string;
  readonly x: number;
  readonly y: number;
}
export type LayoutOutput =
  | { readonly key: string; readonly points: readonly LayoutPoint[] }
  | { readonly key: string; readonly error: string };

export function layoutVectors(topics: readonly StoredTopic[]): {
  ids: string[];
  vectors: number[][];
} {
  if (topics.length > 2000)
    throw new Error(
      "The map supports at most 2,000 topics. Narrow the selection; the list remains available.",
    );
  const sorted = [...topics].sort((a, b) => a.id.localeCompare(b.id));
  const dimensions = sorted[0]?.centroid.length ?? 0;
  if (sorted.length * dimensions > 2_000_000)
    throw new Error("These centroids exceed the map memory bound. Narrow the selection.");
  return {
    ids: sorted.map((topic) => topic.id),
    vectors: sorted.map((topic) => {
      const norm = Math.hypot(...topic.centroid);
      if (
        !dimensions ||
        topic.centroid.length !== dimensions ||
        !Number.isFinite(norm) ||
        norm <= 0
      )
        throw new Error("The map needs compatible finite selected centroids.");
      return topic.centroid.map((value) => value / norm);
    }),
  };
}
export function seededRandom(seed: number): () => number {
  let state = seed >>> 0;
  return () => {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    return state / 4294967296;
  };
}
