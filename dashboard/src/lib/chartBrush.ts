/** Vega-Lite names the selected field after its time-unit transform. */
export function chartBrushRange(value: unknown): readonly [number, number] | null {
  if (!value || typeof value !== "object" || Array.isArray(value)) return null;
  for (const range of Object.values(value)) {
    if (
      Array.isArray(range) &&
      range.length === 2 &&
      typeof range[0] === "number" &&
      typeof range[1] === "number" &&
      range.every(Number.isFinite) &&
      range[0] < range[1]
    )
      return [range[0], range[1]];
  }
  return null;
}
