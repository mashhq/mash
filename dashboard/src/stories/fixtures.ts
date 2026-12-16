// Made-up data for stories: the demo's history (src/demo), read through the
// same parsers the dashboard reads `mash dash` with. A story never shows real
// chats; what the demo lacks is made up here, in the demo's own world.
import { respond } from "../demo/backend";
import { insightFixture } from "../demo/insights";
import { type DemoVariant, demoQuestionAnswer } from "../demo/questionAnswer";
import { themeFixture } from "../demo/themes";
import { traceDemo } from "../demo/trace";
import { usageDemo, usageFixture } from "../demo/usage";
import { type Catalog, parseCatalog } from "../lib/api";
import { type Group, groupChats } from "../lib/browse";
import { type ChatChapters, parseChapters } from "../lib/chapters";
import { activityQuery, defaultInsightFilters } from "../lib/insightQueries";
import { parseResult } from "../lib/insights";
import { type Project, type Projects, parseProjects } from "../lib/projects";
import { type NativeRecord, parseRecordPage, type Revision } from "../lib/records";
import {
  parseChatReferences,
  parseReferencePage,
  type Reference,
  type TouchingChat,
} from "../lib/references";
import type { QuestionAnswer } from "../lib/reportDocuments";
import type { Answer, ReadPath } from "../lib/routes";
import { type Machine, parseMachines } from "../lib/services.svelte";
import { defaultThemeControls } from "../lib/themeControls";
import { defaultThemeOptions } from "../lib/themeScope";
import { parseThemeResult, type ThemeResult } from "../lib/themes";
import { buildTrace, type ChatTrace } from "../lib/trace";
import {
  type CallRow,
  parseCalls,
  parseTurns,
  type TurnRow,
  traceQueries,
} from "../lib/traceQueries";
import type { ChatSummary } from "../lib/types";
import { usageEvidenceQuery } from "../lib/usageQueries";
import { defaultUsageFilters } from "../lib/usageState";
import { clusterScaleFixture } from "./clusterScaleFixture";
import { clusterSpreadFixture } from "./clusterSpreadFixture";
import distributions from "./insightDistributions.json";

/** Synthetic results produced through the Python chart API. */
export const distributionResults = {
  pie: parseResult(distributions.pie),
  donut: parseResult(distributions.donut),
  histogram: parseResult(distributions.histogram),
  horizontal: parseResult(distributions.horizontal),
};

/** The clock every fixture is dated from; the visual baselines stop it. */
export const now = Date.now();
export const themeTopicResult = parseThemeResult(
  themeFixture({ ...defaultThemeOptions(), selection: {} }, now),
);
export const projectTimelineResult = parseThemeResult(
  themeFixture(
    {
      ...defaultThemeOptions(),
      unit: "turn",
      selection: {},
      timeline: { interval: "day", min_share: 0.15, min_units: 1 },
    },
    now,
  ),
);
export const themeAssignmentResult = parseThemeResult(
  themeFixture(
    {
      ...defaultThemeOptions(),
      topic_count: "auto",
      selection: {},
      controls: { ...defaultThemeControls(), topic_algorithm: "bertopic" },
    },
    now,
  ),
);
export const themeClusterResult = parseThemeResult(
  themeFixture({ ...defaultThemeOptions("clusters"), selection: {} }, now),
);
/** Related chats at three sizes: two small groups, a busy history and a whole fleet's (made on request). */
export const themeClusterFewResult = parseThemeResult(clusterSpreadFixture(now));
export const themeClusterManyResult = parseThemeResult(clusterScaleFixture(now, 1200));
export function themeClusterFleetResult(): ThemeResult {
  return parseThemeResult(clusterScaleFixture(now, 5000));
}
/** Related chats of any number, for a map's sizes. */
export function themeClusterSizedResult(count: number): ThemeResult {
  return parseThemeResult(clusterScaleFixture(now, count));
}
export const themeCategoryResult = parseThemeResult(
  themeFixture(
    {
      ...defaultThemeOptions(),
      selection: {},
      controls: {
        ...defaultThemeControls(),
        categories: [
          {
            id: "search",
            name: "Search and indexing",
            description: "Improving retrieval and index speed",
            examples: [],
          },
          {
            id: "design",
            name: "Product design",
            description: "Improving interface design and usability",
            examples: [],
          },
        ],
      },
    },
    now,
  ),
);
export const themeExcludedResult = parseThemeResult(
  themeFixture(
    {
      ...defaultThemeOptions(),
      selection: {},
      controls: {
        ...defaultThemeControls(),
        qualification: {
          min_units: 1,
          min_chats: 10000,
          min_days: 0,
          min_projects: 0,
          min_weight: 0.2,
        },
      },
    },
    now,
  ),
);
const insightQuery = activityQuery(defaultInsightFilters("UTC"), "UTC");
export const insightResult = {
  ...insightFixture(insightQuery.sql, insightQuery.parameters, now),
  visualization: insightQuery.chart ?? null,
  warnings: [],
};
export const usageResults = {
  usage: usageFixture("usage", defaultUsageFilters("UTC"), now),
  models: usageFixture("models", defaultUsageFilters("UTC"), now),
  responses: usageFixture("responses", defaultUsageFilters("UTC"), now),
  turns: usageFixture("turns", defaultUsageFilters("UTC"), now),
  sessions: usageFixture("sessions", defaultUsageFilters("UTC"), now),
  tools: usageFixture("tools", defaultUsageFilters("UTC"), now),
};
export const usageEvidenceResult = required(
  usageDemo({ ...usageEvidenceQuery("usage", defaultUsageFilters("UTC"), "UTC") }, now) ??
    undefined,
  "usage evidence",
);
export const instructionFinding = {
  title: "Check the focused tests",
  instruction: "Run the focused tests before committing the change.",
  evidence: [
    {
      source_id: "demo-laptop",
      node: "laptop",
      chat_id: "demo-test-guidance",
      message_id: "demo-message-1",
      quote: "Run the focused tests before committing the change.",
    },
  ],
};

/** The demo's answer to one read, as `mash dash` would send it. */
export function demoAnswer<P extends ReadPath>(path: P, query = ""): Answer<P> {
  const reply = respond(`${path}${query}`, "GET", now);
  if (reply.status !== 200) throw new Error(`the demo does not answer ${path}${query}`);
  return reply.body as Answer<P>;
}

export const catalog: Catalog = parseCatalog(demoAnswer("/api/chats"));
const records: readonly NativeRecord[] = parseRecordPage(demoAnswer("/api/records")).records;

/** The demo's projects, and each one's chats, by key. */
export const projects: Projects = parseProjects(demoAnswer("/api/projects"));
export const projectGroups: readonly Group[] = groupChats(catalog.chats, (chat) => chat.projectKey);
/** A demo project by its name, with its chats. */
export function projectNamed(name: string): { project: Project | undefined; group: Group } {
  const project = projects.projects.find((entry) => entry.name === name);
  const group = projectGroups.find((entry) => entry.key === project?.key || entry.name === name);
  if (!group) throw new Error(`no project ${name} in the demo`);
  return { project, group };
}

/** A chat by its id in the demo's history. */
export function chat(id: string): ChatSummary {
  const found = catalog.all.find((entry) => entry.id === id);
  if (!found) throw new Error(`no chat ${id} in the demo`);
  return found;
}

/** The rows of a demo chat's trace, read the way its trace page reads them. */
export function traceRows(id: string): { turns: TurnRow[]; calls: CallRow[] } {
  const queries = traceQueries(id, chat(id).machine);
  const turns = required(traceDemo({ ...queries.turns }, now) ?? undefined, "trace turns");
  const calls = required(traceDemo({ ...queries.calls }, now) ?? undefined, "trace calls");
  return { turns: parseTurns(turns), calls: parseCalls(calls) };
}

/** A demo chat's trace. */
export function traceOf(id: string): ChatTrace {
  const rows = traceRows(id);
  return buildTrace(rows.turns, rows.calls);
}

/** The first of the demo's memories of one kind. */
export function recordOf(kind: string): NativeRecord {
  const found = records.find((entry) =>
    entry.revisions.some(
      (revision) => revision.revision === entry.currentRevision && revision.details.kind === kind,
    ),
  );
  if (!found) throw new Error(`no ${kind} in the demo`);
  return found;
}

/** A memory with its current revision changed, and what else is true of the record. */
export function revised(
  record: NativeRecord,
  change: Partial<Revision>,
  top: Partial<NativeRecord> = {},
): NativeRecord {
  return {
    ...record,
    ...top,
    revisions: record.revisions.map((revision) =>
      revision.revision === record.currentRevision ? { ...revision, ...change } : revision,
    ),
  };
}

/** The memories the demo's sign-in chat recalled, with that chat's reads. */
export function recalledRecords(): readonly NativeRecord[] {
  const query = "?recalled_in=sign-in-tokens&recalled_node=laptop";
  return parseRecordPage(demoAnswer("/api/records", query)).records;
}

/** The references the demo finds in one of its chats. */
export function chatReferences(id: string): readonly Reference[] {
  const query = `?${new URLSearchParams({ id, node: chat(id).machine })}`;
  return parseChatReferences(demoAnswer("/api/references", query)).references;
}

/** The demo's chats that touched one reference. */
export function touchingChats(kind: Reference["kind"], key: string): readonly TouchingChat[] {
  const query = `?${new URLSearchParams({ kind, key })}`;
  return parseReferencePage(demoAnswer("/api/reference", query)).chats;
}

/** The demo has no note, so one is made from its first preference. */
export function note(): NativeRecord {
  const from = recordOf("preference");
  return revised(
    from,
    {
      statement: "The staging database is refreshed from production every Sunday night.",
      details: { kind: "note", state: "active" },
    },
    { id: "record-staging-refresh", icon: "calendar-blank" },
  );
}

/** A chat an agent started as a subagent, and the chat that started some. */
export const subagentChat: ChatSummary = required(
  catalog.all.find((entry) => entry.subagent),
  "a subagent chat",
);
export const parentChat: ChatSummary = required(
  catalog.all.find((entry) => entry.subagents),
  "a chat with subagents",
);

/** A value the demo is known to hold; a story fails loudly when it stops holding it. */
export function required<T>(value: T | undefined, what: string): T {
  if (value === undefined) throw new Error(`the demo has no ${what}`);
  return value;
}

type WireMachine = Answer<"/api/services">["machines"][number];
type WireService = WireMachine["services"][number];

/** The demo's laptop as `/api/services` reports it, with some of it changed. */
export function wireMachine(
  change: Partial<WireMachine> = {},
  services: (service: WireService) => WireService = (service) => service,
): WireMachine {
  const laptop = demoAnswer("/api/services/local");
  return { ...laptop, ...change, services: laptop.services.map(services) };
}

/** One machine's services as the services page lists them, with their controls. */
export function controlled(states: Readonly<Record<string, WireService["state"]>>): Machine {
  const summary = { healthy: "Running", stopped: "Stopped", failed: "Exited with status 1" };
  const wire = wireMachine({}, (service) => {
    const state = states[service.kind];
    if (state !== "healthy" && state !== "stopped" && state !== "failed") return service;
    return {
      ...service,
      state,
      summary: summary[state],
      pid: state === "healthy" ? 4821 : null,
      actions: state === "healthy" ? ["restart", "stop"] : ["start"],
      control_revision: "story",
    };
  });
  return required(parseMachines({ machines: [wire] })[0], "machine");
}

const storyHour = 3_600_000;
/** A made-up long storefront chat's chapters; `titled` adds model-written names. */
/** Each chapter's line from Mashy, by its title. */
const storyDescriptions: Readonly<Record<string, string>> = {
  "Why sign-out fails": "Traced stale sessions to long-lived cookies that sign-out never revoked.",
  "Short-lived tokens": "Replaced the cookies with short-lived tokens and a refresh endpoint.",
  "Mobile keychain storage": "Checked token rotation against how the mobile app stores its keys.",
  "Checkout test failure": "Fixed the checkout test that expected the old session cookie.",
};

/**
 * A long chat's chapters; `titled` adds what an annotation run writes when
 * the reader presses Summarize: a name and a line for each, and a summary.
 */
export function storyChapters(titled = false): ChatChapters {
  const start = Date.UTC(2026, 11, 9, 13, 20);
  const chapter = (
    first: number,
    last: number,
    turns: number,
    hours: number,
    opening: string,
    title: string,
  ) => ({
    message_id: `long-sign-in-${first}`,
    first_ordinal: first,
    last_ordinal: last,
    messages: last - first + 1,
    turns,
    started_at: start + hours * storyHour,
    boundary: first === 0 ? ("start" as const) : ("shift" as const),
    opening,
    ...(titled ? { title, description: storyDescriptions[title] ?? null } : {}),
  });
  return parseChapters({
    chat_id: "long-sign-in",
    unit: "turns",
    basis: "similarity",
    ...(titled
      ? {
          summary:
            "Set out to fix sign-out that left people signed in on other devices. Replaced long-lived cookies with short-lived tokens, checked the mobile app's key storage, and fixed the one test the change broke.",
        }
      : {}),
    chapters: [
      chapter(
        0,
        41,
        6,
        0,
        "Sign-out is unreliable: people stay signed in on other devices for days",
        "Why sign-out fails",
      ),
      chapter(
        42,
        97,
        9,
        1.5,
        "OK, go with the tokens. Keep the mobile app on the same scheme.",
        "Short-lived tokens",
      ),
      chapter(
        98,
        130,
        5,
        19,
        "can you check the refresh token rotation against the mobile keychain…",
        "Mobile keychain storage",
      ),
      chapter(
        131,
        170,
        4,
        21,
        "why does the checkout test fail after the token change",
        "Checkout test failure",
      ),
    ],
  });
}

/** One long agent run's chapters, which have no names without a model. */
export function storyRunChapters(): ChatChapters {
  return parseChapters({
    chat_id: "invoice-run",
    unit: "messages",
    basis: "similarity",
    chapters: [0, 23, 61].map((first, index, starts) => ({
      message_id: `invoice-run-${first}`,
      first_ordinal: first,
      last_ordinal: (starts[index + 1] ?? 90) - 1,
      messages: (starts[index + 1] ?? 90) - first,
      boundary: first === 0 ? ("start" as const) : ("shift" as const),
    })),
  });
}
export {
  storyAnnotation,
  storyBackground,
  storyChatSubjects,
  storyChatTopics,
  storyEstimate,
  storyRun,
} from "./annotations";

/** A made-up answer to a report's own question, in one of its states. */
export function storyQuestionAnswer(
  options: { readonly variant?: DemoVariant; readonly proxy?: boolean } = {},
): QuestionAnswer {
  const answer = demoQuestionAnswer("Where did I get stuck this month?", options.variant);
  if (!options.proxy) return answer;
  return {
    ...answer,
    question: "How much agent time went to tests last week?",
    header: {
      ...answer.header,
      interpretation: "Time tool calls spent running test programs last week",
      pieces: [{ rung: 1, label: "Counted from history", chats: 0, proxy: true }],
      coverage: null,
    },
    parts: [
      {
        text: "Test commands ran for 41.5 minutes across 37 runs.",
        citations: [],
        figures: ["f1", "f2"],
        rung: 1,
      },
    ],
    unrecorded: [],
    annotate: null,
  };
}
