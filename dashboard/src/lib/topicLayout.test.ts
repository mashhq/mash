import { UMAP } from "umap-js";
import { describe, expect, it } from "vitest";
import { storedTopicFixture } from "../demo/storedTopics";
import { layoutParameters, layoutVectors, seededRandom } from "./topicLayout";

describe("display-only topic layout", () => {
  it("sorts stable IDs and reproduces coordinates with the exact pinned seed", () => {
    const topics = storedTopicFixture({ selection: {} }, Date.UTC(2026, 11, 18)).topics;
    const original = JSON.stringify(topics);
    const first = layoutVectors(topics);
    const second = layoutVectors([...topics].reverse());
    expect(second).toEqual(first);
    const coordinates = () =>
      new UMAP({
        nNeighbors: Math.min(3, first.vectors.length - 1),
        nEpochs: 20,
        random: seededRandom(layoutParameters.seed),
      }).fit(first.vectors);
    const positions = coordinates();
    expect(coordinates()).toEqual(positions);
    expect(positions.flat().every(Number.isFinite)).toBe(true);
    expect(JSON.stringify(topics)).toBe(original);
  });
  it("refuses oversized or incompatible centroids before fitting", () => {
    const topics = storedTopicFixture({ selection: {} }, Date.now()).topics;
    const topic = topics[0];
    if (!topic) throw new Error("fixture topics");
    expect(() => layoutVectors(Array.from({ length: 2001 }, () => topic))).toThrow(/2,000/);
    expect(() => layoutVectors([{ ...topic, centroid: [Number.NaN] }])).toThrow(/finite/);
    expect(() => layoutVectors([topic, { ...topic, centroid: [1] }])).toThrow(/compatible/);
  });
});
