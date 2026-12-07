import { expect, type Page, test } from "@playwright/test";
import { fitsViewport } from "./shell";

// A chat's trace: reached from the chat's header, drawn from its stored turns
// and tool calls, honest about runtimes nobody measured and about the ones
// estimated from message times, and a way back into
// the transcript at the turn or call the reader picks.
const now = Date.now();
const start = now - 3_600_000;
const session = {
  chat_id: "session",
  node_id: "laptop",
  provider: "claude-code",
  title: "Ship the 0.2.0 release",
  project: "/work/mash",
  created_at: start,
  updated_at: now - 60_000,
  subagents: 1,
};
const child = {
  chat_id: "agent-windows",
  node_id: "laptop",
  provider: "claude-code",
  title: "Work ONLY in /work/mash",
  project: "/work/mash",
  updated_at: now - 120_000,
  subagent: {
    parent_chat_id: "session",
    label: "Fix the failing Windows test suite",
    role: "general-purpose",
    spawn_call_id: "toolu_windows",
  },
};
const messages = [
  { id: "ask", ordinal: 0, role: "user", content: "get the windows tests green" },
  {
    id: "spawn",
    ordinal: 1,
    role: "assistant",
    content: "",
    tools: { tool_calls: [{ call_id: "toolu_windows", name: "Agent", input: {} }] },
  },
  { id: "tagged", ordinal: 2, role: "assistant", content: "Tagged v0.2.0." },
  { id: "again", ordinal: 3, role: "user", content: "try the other fix instead" },
  { id: "done", ordinal: 4, role: "assistant", content: "Done the other way." },
];
const turns = {
  names: [
    "turn_id",
    "boundary",
    "message_id",
    "ordinal",
    "role",
    "preview",
    "started_ms",
    "ended_ms",
  ],
  rows: [
    ["t0", "start", "ask", 0, "user", "get the windows tests green", start, start + 400_000],
    [
      "t3",
      "branch",
      "again",
      3,
      "user",
      "try the other fix instead",
      start + 1_000_000,
      start + 1_100_000,
    ],
  ],
};
const calls = {
  names: [
    "id",
    "tool_name",
    "tool_kind",
    "call_id",
    "status",
    "message_id",
    "ordinal",
    "started_ms",
    "duration_ms",
    "estimated_ms",
  ],
  rows: [
    // Estimated from message times: its own kind of bar, and its own total.
    ["c1", "Agent", null, "toolu_windows", "completed", "spawn", 1, start + 10_000, null, 90_000],
    ["c2", "Bash", null, "b1", "completed", "spawn", 1, start + 120_000, 10_000, null],
    ["c3", "Bash", null, "b2", "failed", "spawn", 1, start + 140_000, 12_000, null],
    ["c4", "Bash", null, "b3", "completed", "spawn", 1, start + 160_000, 13_000, null],
    // Never timed: it must not be drawn as a bar or added to any total. Named
    // by its kind, as an agent that records no tool name leaves it.
    ["c5", null, "fileChange", "e1", null, "spawn", 1, start + 200_000, null, null],
  ],
};
function result(table: { names: string[]; rows: unknown[][] }, sql: string) {
  return {
    columns: table.names.map((name) => ({ name, type: "TEXT" })),
    rows: table.rows,
    truncated: false,
    warnings: [],
    visualization: null,
    provenance: {
      source_revision: "r1",
      sources: [],
      sql,
      parameters: {},
      executed_at: new Date(now).toISOString(),
    },
  };
}

async function mock(page: Page, traceFails = false): Promise<void> {
  await page.route("**/api/**", (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/records")
      return route.fulfill({ json: { records: [], next_offset: null } });
    if (url.pathname === "/api/chats")
      return route.fulfill({
        json: { local_node: "laptop", truncated: false, chats: [session, child] },
      });
    if (url.pathname === "/api/chat" || url.pathname === "/api/view")
      return route.fulfill({ json: { message_count: messages.length, messages } });
    if (url.pathname === "/api/insights/query") {
      const body = route.request().postDataJSON() as {
        sql: string;
        nodes: string[];
        parameters: Record<string, string>;
      };
      if (traceFails)
        return route.fulfill({
          status: 400,
          json: { error: { message: "The analytical service is unavailable." } },
        });
      // One chat on one machine, bound as parameters.
      expect(body.nodes).toEqual(["laptop"]);
      expect(body.parameters).toEqual({ chat: "session", node: "laptop" });
      return route.fulfill({
        json: result(body.sql.startsWith("/* trace:turns */") ? turns : calls, body.sql),
      });
    }
    return route.fulfill({ json: [] });
  });
}

for (const width of [1440, 390]) {
  test.describe(`at ${width}px`, () => {
    test.use({ viewport: { width, height: width > 500 ? 1000 : 844 } });

    test("a chat's trace shows where its time went and leads back into the chat", async ({
      page,
    }) => {
      await mock(page);
      await page.goto("/#/chat/session?node=laptop");
      await expect(page.getByRole("heading", { name: session.title, level: 1 })).toBeVisible();
      await page.getByRole("group", { name: "Chat view" }).getByText("Trace").click();
      await expect(page).toHaveURL(/view=trace/);

      // 35s of measured tool runtime and a 90s estimate in 500s of turns, kept
      // apart; the edit is in neither.
      const accounted = page.getByTestId("trace-accounted");
      await expect(accounted).toContainText(
        "Of the 8m 20s spent in turns, measured tool runtime accounts for 7% and tool time estimated from message times for up to 18%",
      );
      await expect(accounted).toContainText("1 of 5 tool calls has neither");
      await expect(accounted).toContainText("An estimate is an upper bound");
      const figures = page.getByRole("region", { name: "Where the time went" }).locator("dl > div");
      await expect(figures.filter({ hasText: "Measured tool runtime" })).toContainText("35s");
      await expect(figures.filter({ hasText: "Estimated tool time" })).toContainText(
        "up to 1m 30s",
      );
      await expect(page.getByRole("region", { name: "Turns", exact: true })).toContainText(
        "estimate from message times, an upper bound",
      );
      const turnRows = page.getByTestId("trace-turn");
      await expect(turnRows).toHaveCount(2);
      await expect(turnRows.nth(1)).toContainText("Branch");
      await expect(turnRows.nth(1)).toContainText("continues from an earlier point");

      // The three Bash calls in a row read as one loop, which opens to each.
      const loop = page.getByTestId("trace-loop");
      await expect(loop).toContainText("× 3 in a row");
      await expect(loop).toContainText("35s");
      await loop.locator("summary").click();
      await expect(loop.getByTestId("trace-call")).toHaveCount(3);
      await expect(loop.locator(".pill.bad")).toHaveText("failed");

      // The untimed call says so and has a mark where it started, never a bar.
      const edit = page.getByTestId("trace-call").filter({ hasText: "file change" });
      await expect(edit).toContainText("unknown");
      await expect(edit.locator(".tbar")).toHaveCount(0);
      await expect(edit.locator(".tmark")).toHaveCount(1);
      // The estimated call is a hatched bar that says it is an estimate; the
      // measured ones are plain bars.
      const agent = page.getByTestId("trace-call").filter({ hasText: "Agent" });
      await expect(agent.locator(".tbar.est")).toHaveCount(1);
      await expect(agent).toContainText("up to 1m 30s est.");
      await expect(loop.locator(".tbar")).toHaveCount(6);
      await expect(loop.locator(".tbar.est")).toHaveCount(0);
      await expect(turnRows.first().locator("details > summary").first()).toContainText(
        "5 tool calls · 35s + up to 1m 30s est. + 1 unknown",
      );
      await expect(
        agent.getByRole("link", { name: /Subagent: Fix the failing Windows/ }),
      ).toHaveAttribute("href", /#\/chat\/agent-windows\?.*view=trace/);
      expect(await fitsViewport(page)).toBe(true);

      // Picking the branch turn opens the transcript at its first message.
      await turnRows
        .nth(1)
        .getByRole("link", { name: /Turn 2/ })
        .click();
      await expect(page).toHaveURL(/#\/chat\/session\?node=laptop&message=again$/);
      await expect(page.locator("#message-again")).toBeVisible();
      await expect(page.locator("#message-again")).toContainText("try the other fix instead");
    });

    test("a tool call in the trace opens the transcript at that call", async ({ page }) => {
      await mock(page);
      await page.goto("/#/chat/session?node=laptop&view=trace");
      await page
        .getByTestId("trace-call")
        .filter({ hasText: "file change" })
        .getByRole("link")
        .click();
      await expect(page).toHaveURL(/message=spawn$/);
      await expect(page.getByRole("group", { name: "Chat view" })).toBeVisible();
      await expect(page.locator("[data-message]").first()).toBeVisible();
    });

    test("a trace that cannot be read says so and can be retried", async ({ page }) => {
      await mock(page, true);
      await page.goto("/#/chat/session?node=laptop&view=trace");
      const alert = page.getByRole("alert");
      await expect(alert).toContainText("Couldn’t load this chat’s trace");
      await expect(alert).toContainText("The analytical service is unavailable.");
      await expect(page.getByTestId("trace-turn")).toHaveCount(0);
      // The way back to the transcript stays.
      await page
        .getByRole("group", { name: "Chat view" })
        .getByText("Chat", { exact: true })
        .click();
      await expect(page.locator("#message-ask")).toBeVisible();
    });
  });
}
