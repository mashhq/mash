import template from "../../../insights/src/mash/insights/wordcloud.json";
import { object } from "./insights";
import type { VegaChartSpec } from "./vegaChart";

/** Use the SDK grammar for current results and clouds saved before adaptive sizing. */
export function wordcloudSpec(spec: VegaChartSpec): VegaChartSpec {
  const data = Array.isArray(spec.data) ? spec.data.map(object) : [];
  const words = data.find((entry) => entry.name === "words");
  const metadata = object(spec.usermeta ?? {});
  const transforms = Array.isArray(words?.transform) ? words.transform.map(object) : [];
  const legacy = transforms.find((transform) => transform.type === "wordcloud");
  const textField = metadata["mash.x"] ?? legacyField(object(legacy?.text ?? {}).field);
  const weightField = metadata["mash.y"] ?? legacyField(object(legacy?.fontSize ?? {}).field);
  const marks = Array.isArray(spec.marks) ? spec.marks.map(object) : [];
  if (
    !words ||
    !Array.isArray(words.values) ||
    words.values.length > 25 ||
    typeof textField !== "string" ||
    typeof weightField !== "string" ||
    !marks.length ||
    marks.some((mark) => mark.type !== "text")
  )
    throw new Error("Mash word clouds require bounded inline words and a text mark.");
  const values = words.values.map((entry) => {
    const row = object(entry);
    const text = row[textField];
    const weight = row[weightField];
    if (
      typeof text !== "string" ||
      !text.trim() ||
      typeof weight !== "number" ||
      !Number.isFinite(weight) ||
      weight <= 0
    )
      throw new Error("Mash word clouds require text and positive finite numeric weights.");
    return row;
  });
  const color = object(object(marks[0]?.encode ?? {}).update ?? {}).fill;
  const scales = Array.isArray(spec.scales) ? spec.scales.map(object) : [];
  return {
    ...template,
    ...(spec.title === undefined ? {} : { title: spec.title }),
    config: { ...template.config, ...object(spec.config ?? {}) },
    data: template.data.map((entry) => (entry.name === "words" ? { ...entry, values } : entry)),
    signals: template.signals.map((signal) => {
      if (signal.name === "cloudTextField") return { ...signal, value: textField };
      if (signal.name === "cloudWeightField") return { ...signal, value: weightField };
      return signal;
    }),
    scales: [...template.scales, ...scales.filter((scale) => scale.name === "theme")],
    marks: template.marks.map((mark) =>
      color && mark.name !== "cloud_notice"
        ? { ...mark, encode: { update: { ...mark.encode.update, fill: color } } }
        : mark,
    ),
    usermeta: {
      ...metadata,
      "mash.layout": "wordcloud-v1",
      "mash.x": textField,
      "mash.y": weightField,
    },
  };
}

function legacyField(field: unknown): unknown {
  return typeof field === "string" ? field.replace(/\\([\\.[\]])/g, "$1") : field;
}
