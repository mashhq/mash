import { wordcloudPalette } from "../theme/wordcloud";
import { object } from "./insights";
import type { ThemePresentation } from "./themeControls";
import type { VegaChartSpec } from "./vegaChart";

export function colorWordcloud(
  spec: VegaChartSpec | null,
  presentation: ThemePresentation,
): VegaChartSpec | null {
  if (!spec || !Array.isArray(spec.data) || !Array.isArray(spec.marks)) return spec;
  const colors = new Map(presentation.word_colors.map((word) => [word.term, word.color]));
  return {
    ...spec,
    data: spec.data.map((source) => {
      const data = object(source);
      if (data.name !== "words" || !Array.isArray(data.values)) return source;
      return {
        ...data,
        values: data.values.map((entry, index) => {
          const value = { ...object(entry) };
          delete value.__mash_color;
          const color =
            colors.get(String(value.term)) ??
            (presentation.wordcloud_color_mode === "multicolor"
              ? wordcloudPalette[index % wordcloudPalette.length]
              : undefined);
          return color ? { ...value, __mash_color: color } : value;
        }),
      };
    }),
    marks: spec.marks.map((entry) => {
      const mark = object(entry);
      if (mark.type !== "text") return entry;
      const encode = object(mark.encode);
      const update = object(encode.update);
      const fill = object(update.fill);
      if (typeof fill.signal !== "string" || fill.signal.includes("datum.__mash_color"))
        return entry;
      return {
        ...mark,
        encode: {
          ...encode,
          update: {
            ...update,
            fill: {
              signal: `datum.__mash_color || (${fill.signal})`,
            },
          },
        },
      };
    }),
  };
}
