import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import {
  kindFallback,
  kindTint,
  paletteTint,
  tintColor,
  topicIcon,
  topicIconNames,
  topicIcons,
} from "./topicIcons";

// The list Mash's own types and the Insights runtime are tested against too.
const shared = JSON.parse(
  readFileSync(new URL("../../../crates/mash-model/src/topic_icons.json", import.meta.url), "utf8"),
) as { icons: { name: string; label: string; group: string }[] };

describe("topic icons", () => {
  it("are the shared list, in its order, with its labels and groups", () => {
    expect(
      topicIconNames.map((name) => ({
        name,
        label: topicIcons[name].label,
        group: topicIcons[name].group,
      })),
    ).toEqual(shared.icons.map(({ name, label, group }) => ({ name, label, group })));
  });

  it("draw a different glyph for each name", () => {
    const glyphs = new Set(topicIconNames.map((name) => topicIcons[name].glyph));
    expect(glyphs.size).toBe(topicIconNames.length);
  });

  it("read a name from a newer Mash, or none, as no icon", () => {
    expect(topicIcon("rocket")?.label).toBe("Deploy");
    expect(topicIcon("sparkle")).toBeNull();
    expect(topicIcon("toString")).toBeNull();
    expect(topicIcon(null)).toBeNull();
    expect(topicIcon(undefined)).toBeNull();
  });

  it("tint a memory by its kind and a list by its place in the palette", () => {
    expect(["decision", "preference", "note", "other"].map(kindTint)).toEqual([
      "decision",
      "preference",
      "note",
      "note",
    ]);
    expect([0, 1, 7, 8, 17].map(paletteTint)).toEqual([1, 2, 8, 1, 2]);
    expect(tintColor(3)).toBe("var(--icon-tint-3)");
    expect(tintColor("fix")).toBe("var(--icon-tint-fix)");
    for (const name of Object.values(kindFallback)) expect(topicIcon(name)).not.toBeNull();
  });
});
