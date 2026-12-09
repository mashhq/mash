// The demo's monthly reflection, made up in the demo's own world: Sam's
// storefront, billing service, mobile app and infrastructure. Every quote is
// a message of the demo's history, word for word, as Mash requires.
//
// PENDING CONTRACT: answered here, outside the typed `reads`, until the
// server's contract has `/api/insights/reflection`.
import { projectLabel } from "../lib/browse";
import { chats, localMachine } from "./history";

const source = "demo";
const own = chats.filter((chat) => !chat.subagent);
const ref = (chat_id: string) => ({ source_id: source, chat_id });
const quote = (chat_id: string, position: number, text: string) => ({
  ...ref(chat_id),
  message_id: `${chat_id}-${position}`,
  quote: text,
});

interface DemoPeriod {
  readonly start: string;
  readonly end: string;
  readonly time_zone: string;
}

export function reflectionContext(period: DemoPeriod) {
  return {
    kind: "reflection_context",
    format_version: 1,
    period,
    source_revision: "demo-1",
    coverage: { complete: true },
    read: {
      chats: own.length,
      agents: ["claude-code", "codex", "cursor", "antigravity", "copilot", "opencode"],
      machines: [localMachine, "workstation", "build-box"],
    },
    numbers: {
      busiest_weekday: "tuesday",
      peak_hour: 16,
      days_active: 18,
      days_in_period: 30,
      prompts: 812,
      automated_messages_excluded: 1204,
    },
    repositories: [
      { name: "billing-service", share: 0.39, chats: 16, prompts: 318 },
      { name: "storefront", share: 0.32, chats: 13, prompts: 260 },
      { name: "mobile-app", share: 0.2, chats: 8, prompts: 162 },
      { name: "infra", share: 0.09, chats: 4, prompts: 72 },
    ],
    agents: [
      { agent: "claude-code", share: 0.46 },
      { agent: "codex", share: 0.27 },
      { agent: "cursor", share: 0.15 },
      { agent: "antigravity", share: 0.05 },
      { agent: "copilot", share: 0.05 },
      { agent: "opencode", share: 0.02 },
    ],
    machines: [
      { node: localMachine, share: 0.54 },
      { node: "workstation", share: 0.34 },
      { node: "build-box", share: 0.12 },
    ],
    chats: own.map((chat) => ({
      ref: ref(chat.id),
      title: chat.title,
      first_prompt:
        chat.messages.find((message) => message.role === "user")?.content.slice(0, 280) ?? "",
      repository: projectLabel(chat.project),
      agent: chat.agent,
      machine: chat.machine,
      prompts: chat.messages.filter((message) => message.role === "user").length,
      started_at: period.start,
      cluster: null,
    })),
    repeated_instructions: [],
    repeated_commands: [],
    interruptions: { count: 9, chats: 6 },
    late_sessions: { after_hour: 0, sessions: 7, top_repository: "billing-service" },
    sample: [],
  };
}

export function reflectionWriteup(period: DemoPeriod, by: "agent" | "mashy" = "agent") {
  return {
    kind: "reflection",
    format_version: 1,
    period,
    source_revision: "demo-1",
    generated_by:
      by === "agent"
        ? { via: "agent", agent: "claude-code" }
        : { via: "mashy", agent: null, model: "demo-model" },
    generated_at: period.end,
    headline: "Moving billing to safer ground and sign-in to short-lived tokens",
    summary:
      "Most of the month went to the billing service and the storefront's sign-in. You ask for options first, then choose, and you keep agents to the part of a plan you agreed to.",
    topics: [
      {
        name: "Billing data and exports",
        description: "Invoice export jobs, renamed tables, refund rounding",
        chats: ["invoice-export-queue", "rename-billing-tables", "refund-rounding"].map(ref),
      },
      {
        name: "Sign-in on web and mobile",
        description: "Short-lived tokens, keychain storage, service authentication",
        chats: ["sign-in-tokens", "mobile-keychain-follow-up", "service-authentication"].map(ref),
      },
      {
        name: "Checkout and search speed",
        description: "A flaky checkout test, the product search query",
        chats: ["flaky-checkout-test", "product-search-speed"].map(ref),
      },
      {
        name: "Offline mobile",
        description: "An offline cart that syncs, push permissions",
        chats: ["offline-cart", "notification-permissions"].map(ref),
      },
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

/** The demo's answer to `GET /api/insights/reflection`. */
export function reflectionDemo(params: URLSearchParams): { status: number; body: unknown } {
  const start = params.get("start");
  const end = params.get("end");
  const time_zone = params.get("tz");
  if (!start || !end || !time_zone)
    return { status: 400, body: { error: { message: "Choose a period for the reflection." } } };
  const period = { start, end, time_zone };
  // The month in progress has not been written yet; finished months have.
  const written = Date.parse(end) <= Date.now();
  return {
    status: 200,
    body: {
      context: reflectionContext(period),
      writeup: written ? reflectionWriteup(period) : null,
      writeup_state: written ? "current" : "none",
    },
  };
}
