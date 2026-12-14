// Shared report content types and presentation helpers.
import type { Wire } from "./routes";

export type ReflectionContext = Wire["Context"];
export type ReflectionWriteup = Wire["Writeup"];
export type Evidence = Wire["Quote"];
export type Observation = Wire["Observation"];
export type Friction = Wire["Friction"];
export type FixAction = ReflectionWriteup["frictions"][number]["fix"]["actions"][number];
export type Automation = Wire["Automation"];
export type ProjectHabits = Wire["ProjectHabits"];
export type AreaTag = Wire["AreaTag"];
type Area = Wire["Area"];
export type ChatRef = ReflectionWriteup["topics"][number]["chats"][number];
export type MemoryFacts = Wire["MemoryFacts"];
export type CitedRecord = Wire["CitedRecord"];
export type LeanedOn = Wire["LeanedOn"];

export interface Share {
  readonly name: string;
  readonly share: number;
}

/** The context's chat a reference names, for its machine and title. */
export function findChat(
  context: ReflectionContext,
  target: ChatRef,
): ReflectionContext["chats"][number] | undefined {
  return context.chats.find(
    (chat) => chat.ref.chat_id === target.chat_id && chat.ref.source_id === target.source_id,
  );
}

export interface Topic {
  readonly name: string;
  /** Its topic icon: Mashy's, else the one Mash matched; null for neither. */
  readonly icon: string | null;
  readonly description: string;
  /** Counted by Mash; null from a writeup saved before Mash counted it. */
  readonly share: number | null;
  readonly repository: string | null;
  /** The chats the writer put in it. */
  readonly chats: readonly ChatRef[];
}

/**
 * The writeup's topics, largest share first, with the repository most of
 * their chats are in, if most are in one. Mash counts the shares; the model
 * only names.
 */
export function topicsOf(
  context: ReflectionContext,
  writeup: Pick<ReflectionWriteup, "topics">,
): Topic[] {
  const topics = writeup.topics.map((topic) => {
    const chats = topic.chats.flatMap((ref) => findChat(context, ref) ?? []);
    const repositories = new Map<string, number>();
    for (const chat of chats)
      if (chat.repository)
        repositories.set(chat.repository, (repositories.get(chat.repository) ?? 0) + 1);
    const top = [...repositories].sort((a, b) => b[1] - a[1])[0];
    return {
      name: topic.name,
      icon: topic.icon ?? null,
      description: topic.description,
      share: topic.share ?? null,
      repository: top && top[1] * 2 > chats.length ? top[0] : null,
      chats: topic.chats,
    };
  });
  return topics.sort((a, b) => (b.share ?? -1) - (a.share ?? -1));
}

/** What each area is called on the page, and what it covers. */
const areaNames: Readonly<Record<Area, { readonly name: string; readonly covers: string }>> = {
  ui_ux: { name: "UI and UX", covers: "Interfaces, layout and interaction" },
  performance: { name: "Performance", covers: "Speed, memory and cost" },
  reliability: { name: "Reliability", covers: "Bugs, failures and recovery" },
  code_quality: { name: "Code quality", covers: "Structure, refactoring and naming" },
  testing: { name: "Testing", covers: "Tests and checks" },
  docs: { name: "Docs", covers: "Documentation and guides" },
  tooling_deploy: {
    name: "Tooling and deploys",
    covers: "Build, CI, deployment and agent setup",
  },
  security_privacy: { name: "Security and privacy", covers: "Secrets, access and masking" },
  product_strategy: { name: "Product", covers: "Scope, features and positioning" },
  data_research: { name: "Data and research", covers: "Analytics, benchmarks and experiments" },
  communication: { name: "Communication", covers: "Talks, posts and launch material" },
};

export interface AreaRow {
  readonly area: Area;
  readonly name: string;
  readonly covers: string;
  readonly share: number;
  readonly chats: number;
}

/**
 * The writeup's areas as share bars, largest first: of the whole month, or
 * of one project's chats when `project` names one. Mash counts every share.
 */
export function areaRows(areas: readonly AreaTag[], project: string | null): AreaRow[] {
  return areas
    .map((tag) => {
      const scoped = project === null ? null : tag.projects.find((item) => item.name === project);
      return {
        area: tag.area,
        ...areaNames[tag.area],
        share: project === null ? (tag.share ?? 0) : (scoped?.share ?? 0),
        chats: project === null ? tag.chats.length : (scoped?.chats ?? 0),
      };
    })
    .filter((row) => row.chats > 0)
    .sort((left, right) => right.share - left.share || left.name.localeCompare(right.name));
}

/** The projects the areas break down by: those the writeup has habits for. */
export function areaProjects(areas: readonly AreaTag[]): string[] {
  return [...new Set(areas.flatMap((tag) => tag.projects.map((item) => item.name)))];
}
