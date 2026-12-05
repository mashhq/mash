import { expect, it } from "vitest";
import template from "../../../insights/src/mash/insights/wordcloud.json";
import { object } from "./insights";
import { wordcloudSpec } from "./wordcloud";

it("upgrades historical native clouds with literal field names and original identities", () => {
  const values = [{ "term.label[0]": "database migrations", amount: 0.8, __mash_row: 9 }];
  const upgraded = wordcloudSpec({
    data: [
      {
        name: "words",
        values,
        transform: [
          {
            type: "wordcloud",
            text: { field: "term\\.label\\[0\\]" },
            fontSize: { field: "amount" },
          },
        ],
      },
    ],
    marks: [{ type: "text" }],
  });
  expect(upgraded.signals).toEqual(
    expect.arrayContaining([
      { name: "cloudTextField", value: "term.label[0]" },
      { name: "cloudWeightField", value: "amount" },
    ]),
  );
  expect(upgraded.data).toEqual(
    template.data.map((entry) => (entry.name === "words" ? { ...entry, values } : entry)),
  );
  expect(upgraded.marks).toEqual(template.marks);
  expect(wordcloudSpec(upgraded)).toEqual(upgraded);
});

it.each([0, -1, Infinity, NaN, "0.8", null])("rejects invalid cloud weight %s", (weight) => {
  expect(() =>
    wordcloudSpec({
      ...template,
      data: [{ name: "words", values: [{ term: "tests", weight }] }],
    }),
  ).toThrow("positive finite");
});

it("shares its sizing and omission handling grammar with the SDK", () => {
  const chart = wordcloudSpec(template);
  expect(chart.signals).toEqual(template.signals);
  const data = (chart.data as unknown[]).map(object);
  expect(data.find((entry) => entry.name === "omitted")?.transform).toEqual([
    { type: "filter", expr: "datum.__mash_size === 0" },
  ]);
  expect(chart.marks).toEqual(template.marks);
});

it("preserves saved titles and category palettes before dashboard theming", () => {
  const config = { range: { category: ["#112233", "#abcdef"] } };
  const chart = wordcloudSpec({ ...template, title: "Saved cloud", config });
  expect(chart.title).toBe("Saved cloud");
  expect(chart.config).toMatchObject(config);
});
