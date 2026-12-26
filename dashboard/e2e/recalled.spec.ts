import { expect } from "@playwright/test";
import { recordFixture } from "./record-fixtures";
import { route, test } from "./routes";

// Beside a chat: the memories its agent was given at the start or asked for,
// read from the service's usage log through the dashboard's record list.
// Each links to the memory on its own machine, which may not be the chat's,
// and leads back to the chat. A chat that recalled nothing shows no section,
// and the list says since when the log holds reads when it began after the
// chat did.
const started = Date.UTC(2026, 11, 9, 13, 0);
const reads = (asked: number, injected: number, since: number) => ({
  asked,
  injected,
  last_asked_at: asked ? started + 60_000 : null,
  last_injected_at: injected ? started : null,
  agents: asked ? ["codex"] : [],
  recording: true,
  since,
});
const recalled = (id: string, node: string, asked: number, injected: number, since: number) => {
  const record = recordFixture(id, "decision");
  const [revision] = record.revisions;
  if (!revision) throw new Error("the fixture has a revision");
  revision.body.statement = `${id} statement`;
  return { ...record, node_id: node, reads: reads(asked, injected, since) };
};

const asked: URLSearchParams[] = [];
test.beforeEach(async ({ page }) => {
  asked.length = 0;
  await route(page, "**/api/records?**", (r) => {
    const params = new URL(r.request().url()).searchParams;
    const chat = params.get("recalled_in");
    if (chat !== null) asked.push(params);
    const since = chat === "late" ? started + 3_600_000 : started - 86_400_000;
    const records =
      chat === "busy" || chat === "late"
        ? [
            recalled("given", "local", 0, 1, since),
            recalled("asked", "laptop", 2, 0, since),
            recalled("both", "local", 1, 1, since),
          ]
        : [];
    return r.fulfill({ json: { records, next_offset: null } });
  });
  await route(page, "**/api/chats**", (r) =>
    r.fulfill({
      json: {
        local_node: "local",
        truncated: false,
        chats: ["busy", "late", "quiet"].map((id) => ({
          chat_id: id,
          node_id: "local",
          provider: "codex",
          title: `${id} fixture chat`,
          project: "/work/project",
          created_at: started,
          updated_at: started + 600_000,
        })),
      },
    }),
  );
  await route(page, "**/api/chat?**", (r) =>
    r.fulfill({
      json: {
        message_count: 2,
        messages: [0, 1].map((index) => ({
          id: `m${index}`,
          ordinal: index,
          role: index ? "assistant" : "user",
          content: `Message number ${index}.`,
          created_at: started + index * 60_000,
        })),
      },
    }),
  );
  await route(page, "**/api/chapters?**", (r) =>
    r.fulfill({ json: { chat_id: "busy", unit: "turns", basis: "similarity", chapters: [] } }),
  );
});

test("a chat lists what its agent was given at the start and asked for", async ({ page }) => {
  await page.goto("/#/chat/busy?node=local");
  const section = page.locator(".recalled");
  await expect(section.getByRole("heading", { name: "Recalled in this chat" })).toBeVisible();
  const links = section.getByRole("link");
  await expect(links).toHaveCount(3);
  await expect(links.nth(0)).toContainText("given statement");
  await expect(links.nth(0)).toContainText("Given at the start");
  await expect(links.nth(1)).toContainText("Asked for 2 times");
  await expect(links.nth(2)).toContainText("Given at the start, then asked for");
  // The log holds reads from before the chat started: no date to give.
  await expect(section.getByText(/oldest read/)).toHaveCount(0);
  // The chat is named with its machine.
  expect(asked.at(-1)?.get("recalled_in")).toBe("busy");
  expect(asked.at(-1)?.get("recalled_node")).toBe("local");
  // A memory another machine saved opens there, and leads back to the chat.
  const href = await links.nth(1).getAttribute("href");
  const target = new URLSearchParams(href?.split("?")[1]);
  expect(href).toMatch(/^#\/record\/asked\?/);
  expect(target.get("node")).toBe("laptop");
  expect(target.get("back")).toBe("#/chat/busy?node=local&message=");
});

test("the list says since when the log holds reads when it began after the chat", async ({
  page,
}) => {
  await page.goto("/#/chat/late?node=local");
  const section = page.locator(".recalled");
  await expect(section.getByRole("link")).toHaveCount(3);
  await expect(
    section.getByText(/^Since .*, the oldest read Ragabond's usage log holds\.$/),
  ).toBeVisible();
});

test("a chat that recalled nothing shows no section", async ({ page }) => {
  await page.goto("/#/chat/quiet?node=local");
  await expect(page.locator("#message-m1")).toBeVisible();
  await expect.poll(() => asked.some((params) => params.get("recalled_in") === "quiet")).toBe(true);
  await expect(page.getByText("Recalled in this chat")).toHaveCount(0);
});
