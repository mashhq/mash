// The colours and stand-in icons of Your month's topic tiles. Colour carries
// identity, never status: each topic and each area has its own place in the
// palette, with its share bar matching, and a habit, a strength or a repeat
// takes its project's colour, the same wherever that project appears on the
// page. An item whose chats span projects is neutral, as are friction,
// questions and the time pattern; a fix takes the action colour.
import { type Evidence, findChat, type ReflectionContext } from "./reflection";
import type { Wire } from "./routes";
import { paletteTint, type TileTint, type TopicIconName } from "./topicIcons";

type Area = Wire["Area"];

/** Every area in Mash's own order, so an area keeps its colour whatever a page lists. */
const areas: readonly Area[] = [
  "ui_ux",
  "performance",
  "reliability",
  "code_quality",
  "testing",
  "docs",
  "tooling_deploy",
  "security_privacy",
  "product_strategy",
  "data_research",
  "communication",
];

/** An area's icon: the areas are a fixed list, so their icons are too. */
export const areaIcons: Readonly<Record<Area, TopicIconName>> = {
  ui_ux: "layout",
  performance: "lightning",
  reliability: "heartbeat",
  code_quality: "broom",
  testing: "test-tube",
  docs: "book-open",
  tooling_deploy: "rocket",
  security_privacy: "shield-check",
  product_strategy: "list-checks",
  data_research: "chart-bar",
  communication: "chat-text",
};

export function areaTint(area: Area): TileTint {
  return paletteTint(areas.indexOf(area));
}

/** The icon each section draws for an item Mashy gave none and Mash matched none. */
export const sectionIcons = {
  topic: "dots-three-circle",
  repository: "code",
  strength: "check-circle",
  habit: "list-checks",
  friction: "bug",
  fix: "wrench",
  repeat: "arrows-clockwise",
  question: "question",
  time: "clock",
} as const satisfies Record<string, TopicIconName>;

/** A project's tint by name; neutral for none or one the page does not know. */
export type ProjectTints = (name: string | null | undefined) => TileTint;

/**
 * The page's projects, each with a colour: the month's largest first, as the
 * context lists them, then the other repositories of its chats, then the
 * projects only its memory names.
 */
export function projectTints(context: ReflectionContext | null): ProjectTints {
  const names: string[] = [];
  const add = (name: string | null | undefined): void => {
    if (name && !names.includes(name)) names.push(name);
  };
  for (const project of context?.projects ?? []) add(project.name);
  for (const chat of context?.chats ?? []) add(chat.repository);
  for (const project of context?.memory?.settled ?? []) add(project.name);
  return (name) => {
    const index = name ? names.indexOf(name) : -1;
    return index < 0 ? "neutral" : paletteTint(index);
  };
}

/** The tint of an item resting on `evidence`: its chats' project when they share one. */
export function evidenceTint(
  context: ReflectionContext,
  evidence: readonly Evidence[],
  tints: ProjectTints,
): TileTint {
  const repositories = new Set(
    evidence.map((quote) => findChat(context, quote)?.repository ?? null),
  );
  const [only] = repositories;
  return repositories.size === 1 ? tints(only) : "neutral";
}
