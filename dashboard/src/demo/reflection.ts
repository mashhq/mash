// The demo's monthly reflection, made up in the demo's own world: Sam's
// storefront, billing service, mobile app and infrastructure. Every quote is
// a message of the demo's history, word for word, as Ragabond requires.
//
import { projectLabel } from "../lib/browse";
import { periodChoices } from "../lib/reflectionPeriod";
import type { Answer, Wire } from "../lib/routes";
import { chats } from "./history";
import { reflectionMemory } from "./reflectionMemory";
import { message, own, ref } from "./reflectionRefs";
import { reflectionWriteup } from "./reflectionWriteup";

/** What Your month calls a chat's repository: the repository's own name, so a
 * worktree counts with its checkout; a chat without one, its folder's. */
const repositoryName = (chat: { readonly project: string; readonly repository: string }): string =>
  chat.repository
    ? (chat.repository.split("/").pop() ?? chat.repository).replace(/\.git$/, "")
    : projectLabel(chat.project);

type DemoPeriod = Wire["Period"];
/** A project's made-up habits facts: chats, share of prompts, interruptions, pushback. */
function project(
  name: string,
  chats: number,
  share: number,
  interrupted: number,
  pushback: number,
): Wire["Project"] {
  return {
    name,
    chats,
    person_chats: chats,
    prompts: Math.round(share * 120),
    share,
    interruptions: { count: interrupted, chats: interrupted },
    pushback: { prompts: pushback, chats: pushback },
  };
}
const prompts = (chat: (typeof own)[number]): number =>
  chat.messages.filter((message) => message.role === "user").length;
const totalPrompts = own.reduce((sum, chat) => sum + prompts(chat), 0);
/** Chats and prompts by one of a chat's fields, with each one's share of prompts. */
function tally(key: (chat: (typeof own)[number]) => string) {
  const totals = new Map<string, { chats: number; prompts: number }>();
  for (const chat of own) {
    const entry = totals.get(key(chat)) ?? { chats: 0, prompts: 0 };
    totals.set(key(chat), { chats: entry.chats + 1, prompts: entry.prompts + prompts(chat) });
  }
  return [...totals]
    .map(([name, entry]) => ({ key: name, ...entry, share: entry.prompts / totalPrompts }))
    .sort((left, right) => right.share - left.share || left.key.localeCompare(right.key));
}
const sources = [...new Set(own.map((chat) => chat.machine))].map((node) => ({
  id: `demo-${node}`,
  node,
  revision: 1,
  record_revision: "demo-1",
  schema_version: 62,
  coverage: "complete" as const,
}));

const DAY = 86_400_000;
/**
 * The demo machine's home time zone, which Your month counts in. Fixed, so
 * the demo shows the same months and hours whichever browser opens it.
 */
export const demoTimeZone = "UTC";
/**
 * The month a selection names, when it is one "Your month" offers. The demo's
 * reflection holds all of its chats in whichever month is shown, so the
 * month's charts find them there too.
 */
export function demoMonth(
  start: string | number | null | undefined,
  end: string | number | null | undefined,
  now: number,
): { readonly start: number; readonly end: number } | null {
  if (start == null || end == null) return null;
  const [from, to] = [new Date(start).getTime(), new Date(end).getTime()];
  return periodChoices(now, demoTimeZone).some(
    (period) => Date.parse(period.start) === from && Date.parse(period.end) === to,
  )
    ? { start: from, end: to }
    : null;
}
/**
 * When a demo chat happened: its age back from now, or, within a month the
 * reflection shows, the same order spread across the part of it that has passed.
 */
export function demoDate(
  chat: { readonly daysAgo: number },
  now: number,
  month: { readonly start: number; readonly end: number } | null,
): number {
  if (!month) return now - chat.daysAgo * DAY;
  const span = Math.max(0, Math.min(month.end, now) - month.start);
  return month.start + Math.max(0, 1 - chat.daysAgo / 45) * span;
}

export function reflectionContext(period: DemoPeriod): Wire["Context"] {
  return {
    kind: "reflection_context",
    format_version: 2,
    period,
    source_revision: "demo-1",
    history_fingerprint: "demo-1",
    coverage: {
      chats_in_period: own.length,
      chats_listed: own.length,
      messages_read: 812,
      sample_messages: 0,
      sources,
      subagent_chats_excluded: chats.length - own.length,
      undated_messages: 0,
      warnings: [],
    },
    read: {
      chats: own.length,
      agents: [...new Set(own.map((chat) => chat.agent))],
      machines: [...new Set(own.map((chat) => chat.machine))],
    },
    numbers: {
      busiest_weekday: "tuesday",
      peak_hour: 16,
      days_active: 18,
      days_in_period: 30,
      prompts: totalPrompts,
      automated_messages_excluded: 64,
      copied_prompts_excluded: 0,
    },
    repositories: tally(repositoryName).map(({ key, ...rest }) => ({
      name: key,
      ...rest,
    })),
    agents: tally((chat) => chat.agent).map(({ key, ...rest }) => ({ agent: key, ...rest })),
    machines: tally((chat) => chat.machine).map(({ key, ...rest }) => ({ node: key, ...rest })),
    chats: own.map((chat) => ({
      ref: ref(chat.id),
      title: chat.title,
      first_prompt:
        chat.messages.find((message) => message.role === "user")?.content.slice(0, 280) ?? "",
      repository: repositoryName(chat),
      agent: chat.agent,
      machine: chat.machine,
      prompts: prompts(chat),
      started_at: period.start,
      started: null,
      cluster: null,
      interruptions: 0,
      pushback: 0,
    })),
    repeated_instructions: [],
    similar_instructions: [
      {
        text: "can you note that decision so the mobile work picks it up?",
        variants: 3,
        chats: 3,
        times: 3,
        messages: [
          message("sign-in-tokens", 8),
          message("invoice-export-queue", 4),
          message("checkout-outage-review", 4),
        ],
      },
    ],
    repeated_commands: [],
    interruptions: { count: 9, chats: 6 },
    friction: {
      service: "typesafe",
      model: "jev-latest",
      scorer: "pushback-demo",
      threshold: 0.5,
      prompts_scored: 46,
      input_tokens: 26_450,
      pushback: { prompts: 6, chats: 5 },
      sample: [],
    },
    friction_unmeasured: null,
    projects: [
      project("storefront", 7, 0.36, 2, 2),
      project("billing-service", 5, 0.3, 3, 1),
      project("mobile-app", 6, 0.21, 1, 1),
    ],
    late_sessions: {
      after_hour: 0,
      before_hour: 5,
      sessions: 7,
      top_repository: "billing-service",
    },
    sample: [],
    memory: reflectionMemory(period.start),
  };
}

/**
 * The month's prompts by weekday (Monday is 1) and hour, made up to agree
 * with its writeup: Tuesdays are busiest, four in the afternoon is the peak
 * hour, and some weeknights run past midnight.
 */
export function demoActivity(): number[][] {
  const days = [1, 1.35, 1.05, 1.1, 0.8, 0.25, 0.15];
  return days
    .flatMap((weight, index) =>
      Array.from({ length: 24 }, (_, hour) => {
        const work =
          9 * Math.exp(-((hour - 15.8) ** 2) / 8) + 5 * Math.exp(-((hour - 10.5) ** 2) / 4);
        const late = hour <= 2 && index < 5 ? 3 - hour : 0;
        return [index + 1, hour, Math.round(work * weight + late)];
      }),
    )
    .filter((row) => (row[2] ?? 0) > 0);
}

/** How the demo's writing of a period stands: Bondito is writing the month in progress. */
function writingDemo(
  period: DemoPeriod,
  now: number,
): { writing: Answer<"/api/insights/reflection">["writing"] } {
  return {
    writing:
      Date.parse(period.end) <= now
        ? null
        : {
            state: "writing",
            attempt: "demo-month",
            started_at: new Date(now - 40_000).toISOString(),
          },
  };
}

/**
 * The chats whose prompts fell in one hour of the week (Monday is 1), made
 * up as a fixed pick of the demo's chats, each with its prompts that hour:
 * the busiest hours have the most chats, and an hour without prompts none.
 */
export function demoHourChats(weekday: number, hour: number): (string | number)[][] {
  const prompts = demoActivity().find((row) => row[0] === weekday && row[1] === hour)?.[2] ?? 0;
  const count = Math.min(own.length, Math.ceil(prompts / 3));
  return Array.from({ length: count }, (_, index) => {
    const chat = own[(weekday * 7 + hour * 5 + index) % own.length] ?? own[0];
    return [
      chat?.id ?? "",
      chat?.machine ?? "",
      chat?.title ?? "",
      chat?.agent ?? "",
      count - index,
    ];
  });
}

/** The demo's answer to `GET /api/insights/reflection` for a period. */
export function reflectionDemo(
  period: DemoPeriod,
  now: number,
): Answer<"/api/insights/reflection"> {
  // Finished months are written; Bondito is writing the month in progress.
  const written = Date.parse(period.end) <= now;
  return {
    context: reflectionContext(period),
    writeup: written ? reflectionWriteup(period) : null,
    writeup_state: written ? "current" : "none",
    stale_reason: null,
    saved_at: written ? period.end : null,
    writing: writingDemo(period, now).writing ?? null,
  };
}
