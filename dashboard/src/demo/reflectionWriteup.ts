// The demo's written month: Sam's storefront, billing service, mobile app
// and infrastructure, as Bondito might write it. Every quote is a message of
// the demo's history, word for word, as Ragabond requires.
import type { Wire } from "../lib/routes";
import { own, quote, ref } from "./reflectionRefs";

type DemoPeriod = Wire["Period"];

/** An area as Ragabond stores it: tagged by the writer, its shares counted by Ragabond. */
function area(
  name: Wire["Area"],
  share: number,
  ids: readonly string[],
  projects: readonly (readonly [string, number, number])[],
): Wire["AreaTag"] {
  return {
    area: name,
    chats: ids.map(ref),
    share,
    projects: projects.map(([project, part, count]) => ({
      name: project,
      share: part,
      chats: count,
    })),
  };
}

/** A topic as Ragabond stores it: named by the writer, its share counted by Ragabond. */
function topic(
  name: string,
  description: string,
  ids: readonly string[],
  icon?: Wire["TopicIcon"],
): Wire["Writeup"]["topics"][number] {
  return {
    name,
    description,
    chats: ids.map(ref),
    share: ids.length / own.length,
    ...(icon ? { icon } : {}),
  };
}

export function reflectionWriteup(period: DemoPeriod): Wire["Writeup"] {
  return {
    kind: "reflection",
    format_version: 2,
    period,
    source_revision: "demo-1",
    generated_by: { via: "mashy", agent: null, model: "demo-model" },
    generated_at: period.end,
    headline: "Moving billing to safer ground and sign-in to short-lived tokens",
    summary:
      "Most of the month went to the billing service and the storefront's sign-in. You ask for options first, then choose, and you keep agents to the part of a plan you agreed to.",
    topics: [
      topic(
        "Billing data and exports",
        "Invoice export jobs, renamed tables, refund rounding",
        ["invoice-export-queue", "rename-billing-tables", "refund-rounding"],
        "receipt",
      ),
      topic(
        "Sign-in on web and mobile",
        "Short-lived tokens, keychain storage, service authentication",
        ["sign-in-tokens", "mobile-keychain-follow-up", "service-authentication"],
        "key",
      ),
      topic(
        "Checkout and search speed",
        "A flaky checkout test, the product search query",
        ["flaky-checkout-test", "product-search-speed"],
        "lightning",
      ),
      topic("Offline mobile", "An offline cart that syncs, push permissions", [
        "offline-cart",
        "notification-permissions",
      ]),
    ],
    observations: [
      {
        icon: "handshake",
        title: "You keep agents to the part of a plan you agreed to.",
        detail:
          "Twice you approved only some of the steps an agent proposed, and both times it stopped there.",
        evidence: [
          quote("staging-database-costs", 2, "do 1 and 3. not 2, the nightly tests need it"),
          quote("rename-billing-tables", 2, "do steps 1 and 2. leave the views for now"),
        ],
      },
      {
        icon: "question",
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
    areas: [
      area(
        "reliability",
        0.32,
        [
          "flaky-checkout-test",
          "refund-rounding",
          "invoice-export-queue",
          "checkout-outage-review",
          "offline-cart",
        ],
        [
          ["billing-service", 0.6, 3],
          ["storefront", 0.14, 1],
          ["mobile-app", 0.17, 1],
        ],
      ),
      area(
        "security_privacy",
        0.26,
        [
          "sign-in-tokens",
          "mobile-keychain-follow-up",
          "service-authentication",
          "rotate-deploy-keys",
        ],
        [
          ["billing-service", 0.2, 1],
          ["storefront", 0.14, 1],
          ["mobile-app", 0.17, 1],
        ],
      ),
      area(
        "performance",
        0.2,
        ["product-search-speed", "slow-image-uploads", "staging-database-costs"],
        [["storefront", 0.29, 2]],
      ),
      area(
        "ui_ux",
        0.14,
        ["dark-theme", "notification-permissions"],
        [
          ["storefront", 0.14, 1],
          ["mobile-app", 0.17, 1],
        ],
      ),
      area("docs", 0.07, ["docs-hierarchy"], [["mobile-app", 0.17, 1]]),
    ],
    projects: [
      {
        repository: "billing-service",
        tendencies: [
          {
            icon: "list-checks",
            title: "You approve a plan a step at a time.",
            detail:
              "Renames and migrations go ahead in parts, and the rest waits for a later look.",
            evidence: [
              quote("rename-billing-tables", 2, "do steps 1 and 2. leave the views for now"),
            ],
          },
          {
            title: "You ask what breaks before you build.",
            detail: "The export queue started from what happens to a job when its worker dies.",
            evidence: [
              quote("invoice-export-queue", 2, "what happens if a worker dies halfway through?"),
            ],
          },
        ],
      },
      {
        repository: "storefront",
        tendencies: [
          {
            icon: "sliders-horizontal",
            title: "You set the default, then name the one exception.",
            detail: "The dark theme follows the system, with the brand colour kept as it is.",
            evidence: [quote("dark-theme", 2, "keep the brand orange the same in both")],
          },
        ],
      },
      {
        repository: "mobile-app",
        tendencies: [
          {
            icon: "device-mobile",
            title: "You keep mobile on the web's decisions.",
            detail: "The offline cart and sign-in both follow what the storefront already chose.",
            evidence: [quote("offline-cart", 4, "it should use the same sign-in as the website")],
          },
        ],
      },
    ],
    frictions: [
      {
        icon: "key",
        title: "You restate the token scheme each time mobile sign-in comes up.",
        detail:
          "The decision is saved for the storefront, but the mobile chats start by asking for it again.",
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
        fix: {
          icon: "book-open",
          title: "Keep the scheme where mobile work begins.",
          detail: "A note, a skill or a line in the app's AGENTS.md saves the round trip.",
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
      },
      {
        icon: "test-tube",
        title: "Failing Windows tests waited days before anyone looked.",
        detail: "The release stalled on tests that had been red since the previous week.",
        evidence: [quote("release-0-2", 0, "the windows tests have been failing since friday")],
        fix: {
          icon: "bell",
          title: "Hear about a red Windows run the day it happens.",
          detail: "A notice from CI when the Windows job fails on main keeps it from piling up.",
          actions: [],
        },
      },
    ],
    automations: [
      {
        based_on: { kind: "similar", n: 1 },
        icon: "pencil-simple",
        instruction: "Write down the decision we just made",
        times: 3,
        chats: 3,
        evidence: [
          quote("sign-in-tokens", 8, "can you note that decision so the mobile work picks it up?"),
          quote("invoice-export-queue", 4, "write it up as a decision"),
        ],
        automation: {
          kind: "agents_md_rule",
          title: "Save decisions without being asked",
          detail: "A rule in AGENTS.md has agents save each agreed decision to Ragabond memory.",
          draft:
            "## Decisions\nWhen we agree on a decision, save it with /ragabond:save-memory, naming what was decided and why, before moving on.\n",
        },
      },
    ],
    questions: [
      {
        icon: "chat-text",
        text: "What do you keep explaining to your agents that isn't written down anywhere?",
        prompt:
          "Look through my Ragabond history for this month. What do I explain to agents more than once that isn't in AGENTS.md, a skill or Ragabond memory? Quote the messages, then propose where each belongs.",
      },
      {
        icon: "users",
        text: "Which chat this month would you hand to a new teammate, and why?",
        prompt:
          "Find my chats from this month that ended with a merged change. Help me pick one that best shows how we work on the billing service, and draft a short note explaining it.",
      },
    ],
    time_pattern:
      "You often work after midnight, mostly on the billing service: 7 late sessions this month.",
    time_pattern_icon: "moon",
  };
}
