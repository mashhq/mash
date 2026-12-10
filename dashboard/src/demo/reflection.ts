// The demo's monthly reflection, made up in the demo's own world: Sam's
// storefront, billing service, mobile app and infrastructure. Every quote is
// a message of the demo's history, word for word, as Mash requires.
//
import { projectLabel } from "../lib/browse";
import { periodChoices } from "../lib/reflectionPeriod";
import type { Answer, Wire } from "../lib/routes";
import { chats } from "./history";

const own = chats.filter((chat) => !chat.subagent);
/** Each machine is a source of its own, as the other Insights demos have it. */
const sourceOf = (chat_id: string): string =>
  `demo-${chats.find((chat) => chat.id === chat_id)?.machine ?? "laptop"}`;
const ref = (chat_id: string) => ({ source_id: sourceOf(chat_id), chat_id });
const quote = (chat_id: string, position: number, text: string) => ({
  ...ref(chat_id),
  message_id: `${chat_id}-${position}`,
  quote: text,
});

type DemoPeriod = Wire["Period"];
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
    format_version: 1,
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
    repositories: tally((chat) => projectLabel(chat.project)).map(({ key, ...rest }) => ({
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
      repository: projectLabel(chat.project),
      agent: chat.agent,
      machine: chat.machine,
      prompts: prompts(chat),
      started_at: period.start,
      started: null,
      cluster: null,
    })),
    repeated_instructions: [],
    repeated_commands: [],
    interruptions: { count: 9, chats: 6 },
    late_sessions: {
      after_hour: 0,
      before_hour: 5,
      sessions: 7,
      top_repository: "billing-service",
    },
    sample: [],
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

/** A topic as Mash stores it: named by the writer, its share counted by Mash. */
function topic(name: string, description: string, ids: readonly string[]): Wire["Topic2"] {
  return { name, description, chats: ids.map(ref), share: ids.length / own.length };
}

export function reflectionWriteup(period: DemoPeriod): Wire["Writeup"] {
  return {
    kind: "reflection",
    format_version: 1,
    period,
    source_revision: "demo-1",
    generated_by: { via: "mashy", agent: null, model: "demo-model" },
    generated_at: period.end,
    headline: "Moving billing to safer ground and sign-in to short-lived tokens",
    summary:
      "Most of the month went to the billing service and the storefront's sign-in. You ask for options first, then choose, and you keep agents to the part of a plan you agreed to.",
    topics: [
      topic("Billing data and exports", "Invoice export jobs, renamed tables, refund rounding", [
        "invoice-export-queue",
        "rename-billing-tables",
        "refund-rounding",
      ]),
      topic(
        "Sign-in on web and mobile",
        "Short-lived tokens, keychain storage, service authentication",
        ["sign-in-tokens", "mobile-keychain-follow-up", "service-authentication"],
      ),
      topic("Checkout and search speed", "A flaky checkout test, the product search query", [
        "flaky-checkout-test",
        "product-search-speed",
      ]),
      topic("Offline mobile", "An offline cart that syncs, push permissions", [
        "offline-cart",
        "notification-permissions",
      ]),
    ],
    observations: [
      {
        title: "You keep agents to the part of a plan you agreed to.",
        detail:
          "Twice you approved only some of the steps an agent proposed, and both times it stopped there.",
        evidence: [
          quote("staging-database-costs", 2, "do 1 and 3. not 2, the nightly tests need it"),
          quote("rename-billing-tables", 2, "do steps 1 and 2. leave the views for now"),
        ],
      },
      {
        title: "You ask what breaks before you choose.",
        detail:
          "Queues, offline carts and sign-in all started with a question about the failure case.",
        evidence: [
          quote(
            "invoice-export-queue",
            2,
            "agreed, postgres. what happens if a worker dies halfway through?",
          ),
          quote(
            "offline-cart",
            2,
            "what if the same account changes the cart on two phones while both are offline?",
          ),
        ],
      },
    ],
    suggestion: {
      title: "You restate the token scheme each time mobile sign-in comes up.",
      detail:
        "The decision is saved for the storefront, but the mobile chats start by asking for it again. Keeping it where mobile work begins would save the round trip.",
      evidence: [
        quote(
          "sign-in-tokens",
          2,
          "OK, go with the tokens. Keep the mobile app on the same scheme.",
        ),
        quote(
          "mobile-keychain-follow-up",
          2,
          "Go ahead with the storage change. I’ll check the flow on a phone afterwards.",
        ),
      ],
      actions: [
        {
          kind: "memory",
          statement:
            "The mobile app uses the storefront's sign-in scheme: fifteen-minute access tokens, with the refresh token kept in the device keychain and cleared on sign-out.",
        },
        {
          kind: "skill",
          name: "mobile-sign-in",
          body: "---\nname: mobile-sign-in\ndescription: Use when changing sign-in in the mobile app.\n---\n\n1. The mobile app follows the storefront's token scheme.\n2. Store the refresh token in the device keychain, never the cookie jar.\n3. Clear it on sign-out, then check that a second device cannot refresh.\n",
        },
        {
          kind: "agents_md",
          path: "mobile-app/AGENTS.md",
          diff: "@@ ## Sign-in\n+Sign-in follows the storefront: fifteen-minute access tokens and a\n+refresh token in the device keychain, cleared on sign-out.\n",
        },
      ],
    },
    questions: [
      {
        text: "What do you keep explaining to your agents that isn't written down anywhere?",
        prompt:
          "Look through my Mash history for this month. What do I explain to agents more than once that isn't in AGENTS.md, a skill or Mash memory? Quote the messages, then propose where each belongs.",
      },
      {
        text: "Which chat this month would you hand to a new teammate, and why?",
        prompt:
          "Find my chats from this month that ended with a merged change. Help me pick one that best shows how we work on the billing service, and draft a short note explaining it.",
      },
    ],
    time_pattern:
      "You often work after midnight, mostly on the billing service: 7 late sessions this month.",
  };
}

/** The demo's answer to `GET /api/insights/reflection` for a period. */
export function reflectionDemo(
  period: DemoPeriod,
  now: number,
): Answer<"/api/insights/reflection"> {
  // Finished months are written; Mashy is writing the month in progress.
  const written = Date.parse(period.end) <= now;
  return {
    context: reflectionContext(period),
    writeup: written ? reflectionWriteup(period) : null,
    writeup_state: written ? "current" : "none",
    stale_reason: null,
    saved_at: written ? period.end : null,
    writing: written
      ? null
      : { state: "writing", started_at: new Date(now - 40_000).toISOString() },
  };
}
