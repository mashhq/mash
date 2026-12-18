import { UMAP } from "umap-js";
import {
  type LayoutInput,
  type LayoutOutput,
  layoutParameters,
  layoutVectors,
  seededRandom,
} from "./topicLayout";

self.onmessage = (event: MessageEvent<LayoutInput>) => {
  const { key, topics } = event.data;
  try {
    const { ids, vectors } = layoutVectors(topics);
    const positions =
      vectors.length < 3
        ? vectors.map((_, index) => [index, 0])
        : new UMAP({
            nComponents: 2,
            nNeighbors: Math.min(layoutParameters.neighbors, vectors.length - 1),
            nEpochs: layoutParameters.epochs,
            minDist: layoutParameters.minDist,
            random: seededRandom(layoutParameters.seed),
          }).fit(vectors);
    const points = positions.map((point, index) => {
      const x = point[0];
      const y = point[1];
      const id = ids[index];
      if (!id || x === undefined || y === undefined || !Number.isFinite(x) || !Number.isFinite(y))
        throw new Error("The map returned invalid coordinates.");
      return { id, x, y };
    });
    self.postMessage({ key, points } satisfies LayoutOutput);
  } catch (reason) {
    self.postMessage({
      key,
      error: reason instanceof Error ? reason.message : "Map layout failed.",
    } satisfies LayoutOutput);
  }
};
