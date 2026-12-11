import type { ChartPoint } from "./insightChart";

/**
 * Illustrations explain the two views before a person runs an analysis:
 * themes rising and falling as stacked areas, and chats gathered in groups
 * as points.
 */
export function themeIllustration(kind: "topics" | "clusters"): readonly ChartPoint[] {
  return Array.from({ length: 6 }, (_, group) =>
    Array.from({ length: 25 }, (_, step) => ({
      label: String(
        kind === "topics"
          ? step
          : (group % 3) * 4 + Math.sin(step * 1.7 + group) * (0.5 + step / 40),
      ),
      series: String(group),
      value:
        kind === "topics"
          ? 5 + Math.sin(step / 3 + group * 0.6) * 3 + Math.cos(step / 2 + group)
          : Math.floor(group / 3) * 4 + Math.cos(step * 1.1 + group) * (0.5 + step / 40),
      row: group * 25 + step,
    })),
  ).flat();
}
