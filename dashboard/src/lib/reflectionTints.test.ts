import { describe, expect, it } from "vitest";
import { reflectionCurrent } from "../stories/reflectionFixtures";
import { areaIcons, areaTint, evidenceTint, projectTints, sectionIcons } from "./reflectionTints";
import { topicIcon } from "./topicIcons";

const context = reflectionCurrent.context;
const writeup = reflectionCurrent.writeup;

describe("the colours of Your month's tiles", () => {
  it("give each project one colour wherever it appears", () => {
    const tints = projectTints(context);
    const largest = context.projects.map((project) => tints(project.name));
    expect(largest).toEqual([1, 2, 3]);
    // The same project named by a chat or by memory keeps its colour.
    expect(tints(context.projects[1]?.name)).toBe(2);
    const settled = (context.memory?.settled ?? []).map((project) => tints(project.name));
    expect(settled.every((tint) => tint !== "neutral")).toBe(true);
    expect(new Set(settled).size).toBe(settled.length);
    expect(tints(null)).toBe("neutral");
    expect(tints("nowhere")).toBe("neutral");
    expect(projectTints(null)("storefront")).toBe("neutral");
  });

  it("tint an item by its messages' project, and neutral across projects", () => {
    const tints = projectTints(context);
    const habits = writeup?.projects ?? [];
    for (const project of habits)
      for (const tendency of project.tendencies)
        expect(evidenceTint(context, tendency.evidence, tints)).toBe(tints(project.repository));
    const spanning = writeup?.observations[0];
    expect(spanning && evidenceTint(context, spanning.evidence, tints)).toBe("neutral");
    expect(evidenceTint(context, [], tints)).toBe("neutral");
  });

  it("keep one icon and one colour for each area", () => {
    const areas = Object.keys(areaIcons) as (keyof typeof areaIcons)[];
    expect(areas).toHaveLength(11);
    for (const area of areas) expect(topicIcon(areaIcons[area])).not.toBeNull();
    expect(new Set(Object.values(areaIcons)).size).toBe(areas.length);
    expect(areaTint("ui_ux")).toBe(1);
    expect(areaTint("communication")).toBe(3);
    for (const name of Object.values(sectionIcons)) expect(topicIcon(name)).not.toBeNull();
  });
});
