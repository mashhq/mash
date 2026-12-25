import { expect, type Page, test } from "@playwright/test";
import { recordFixture } from "./record-fixtures";
import { documentLoads, followRail } from "./shell";

const kindNav = (page: Page) => page.getByRole("navigation", { name: "Memory kind" });
const records = (page: Page) => page.getByRole("main").getByRole("article");

test("memory categories work from the page's tabs even when chat history is unavailable", async ({
  page,
}) => {
  await page.route("**/api/chats**", (route) => route.fulfill({ status: 503 }));
  await page.route("**/api/records?**", (route) =>
    route.fulfill({ json: { records: [], next_offset: null } }),
  );
  const documents = documentLoads(page);
  await page.goto("/");
  await expect(page.getByRole("alert")).toContainText("Couldn’t load chats");
  await expect(page.getByText(/Nothing saved yet/)).toBeVisible();
  for (const [label, kind] of [
    ["Decisions", "decision"],
    ["Preferences", "preference"],
  ] as const) {
    await followRail(page, "Memory");
    await kindNav(page).getByRole("link", { name: label, exact: true }).click();
    await expect(page).toHaveURL(new RegExp(`kind=${kind}`));
    await expect(kindNav(page).getByRole("link", { name: label, exact: true })).toHaveAttribute(
      "aria-current",
      "page",
    );
    await expect(page.getByText(/No memory matches these filters/)).toBeVisible();
    await expect(page.getByRole("alert")).toHaveCount(0);
    await page.getByRole("banner").getByRole("link", { name: "Mash overview" }).click();
    await expect(page.getByRole("heading", { name: "Recent memories" })).toBeVisible();
  }
  expect(documents()).toBe(1);
});

test("records filter on submission, expose history and safe citations, and navigate without reloads", async ({
  page,
}) => {
  const errors: string[] = [],
    requests: URL[] = [];
  const documents = documentLoads(page);
  page.on("pageerror", (error) => errors.push(error.message));
  const memory = recordFixture();
  const revision = memory.revisions[0];
  const statement = "Port 8080 <script>window.recordPwned=true</script>";
  const current = {
    ...memory,
    current_revision: 9,
    revisions: [{ ...revision, revision: 9, body: { ...revision?.body, statement } }],
    next_before_revision: 9,
    links: [{ source_id: memory.id, target_id: "decision-1", relation: "supports" }],
    next_link_offset: 128,
  };
  await page.route("**/api/**", (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/chats")
      return route.fulfill({
        json: {
          local_node: "local",
          truncated: false,
          chats: [
            { chat_id: "chat-1", provider: "codex", title: "Source discussion", node_id: "local" },
          ],
        },
      });
    if (url.pathname === "/api/records") {
      requests.push(url);
      const records = url.searchParams.has("kind")
        ? [memory]
        : [
            memory,
            { ...recordFixture("decision-1", "decision"), icon: "rocket" },
            recordFixture("decision-2", "decision"),
          ];
      return route.fulfill({ json: { records, next_offset: null } });
    }
    if (url.pathname === "/api/record") {
      if (url.searchParams.get("id") === "decision-1")
        return route.fulfill({ json: recordFixture("decision-1", "decision") });
      if (url.searchParams.has("before_revision"))
        return route.fulfill({
          json: {
            ...current,
            revisions: [{ ...revision, revision: 8 }],
            next_before_revision: null,
          },
        });
      if (url.searchParams.get("link_offset") === "128")
        return route.fulfill({ json: { ...current, links: [], next_link_offset: null } });
      return route.fulfill({ json: current });
    }
    return route.fulfill({
      json: {
        messages: [
          { id: "message-1", ordinal: 0, role: "user", content: "The service uses port 8080." },
        ],
      },
    });
  });
  await page.goto("/");
  await followRail(page, "Memory");
  await expect(page.getByRole("heading", { name: "Memory", exact: true })).toBeVisible();
  await expect(records(page)).toHaveCount(3);
  // Each row leads with a topic tile: the record's icon, or its kind's own
  // glyph when it has none. The tile is decoration, named only on hover.
  await expect(records(page).locator('.tt[title="Deploy"]')).toHaveCount(1);
  await expect(records(page).locator('.tt[title="Agreement"]')).toHaveCount(1);
  await expect(records(page).locator('.tt[title="Setting"]')).toHaveCount(1);
  await kindNav(page).getByRole("link", { name: "Preferences", exact: true }).click();
  await expect(records(page)).toHaveCount(1);
  const apply = page.getByRole("button", { name: "Apply filters" });
  await expect(apply).toHaveCount(0);
  const beforeDraft = requests.length;
  await page.getByLabel("Search statements").fill("port");
  expect(requests).toHaveLength(beforeDraft);
  await apply.click();
  await expect(page).toHaveURL(/q=port/);
  await expect(records(page)).toHaveCount(1);
  expect(requests).toHaveLength(beforeDraft + 1);
  expect(requests.at(-1)?.searchParams.get("kind")).toBe("preference");
  expect(requests.at(-1)?.searchParams.get("q")).toBe("port");
  const memoryLink = page
    .getByRole("main")
    .getByRole("link", { name: /preference fixture on port/ });
  await memoryLink.click();
  await expect(page.getByRole("heading", { name: statement, exact: true })).toBeVisible();
  expect(await page.evaluate(() => "recordPwned" in window)).toBe(false);
  for (const name of ["Evidence", "Revision history", "Related records"])
    await expect(page.getByRole("heading", { name, exact: true })).toBeVisible();
  await expect(page.getByText(/^Revision 9 \(current\)/)).toBeVisible();
  await page.getByRole("button", { name: "Older revisions" }).click();
  await expect(page.getByText(/^Revision 8:/)).toBeVisible();
  await expect(page.getByRole("heading", { name: statement, exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Newest revisions" }).click();
  await expect(page.getByText(/^Revision 9 \(current\)/)).toBeVisible();
  const related = page.getByRole("link", { name: /this record supports.*decision fixture/ });
  await expect(related).toBeVisible();
  await page.getByRole("button", { name: "More relationships" }).click();
  // The second page of relationships is empty; the way back stays offered.
  await expect(page.getByRole("button", { name: "First relationships" })).toBeVisible();
  await expect(related).toHaveCount(0);
  await page.getByRole("button", { name: "First relationships" }).click();
  await related.click();
  await expect(page.getByText("Keep the old port", { exact: true })).toBeVisible();
  await page.getByRole("link", { name: "Back to memory" }).click();
  await expect(
    kindNav(page).getByRole("link", { name: "Preferences", exact: true }),
  ).toHaveAttribute("aria-current", "page");
  await expect(page.getByLabel("Search statements")).toHaveValue("port");
  await memoryLink.click();
  await page.getByRole("link", { name: /Open the message/ }).click();
  await expect(
    page.locator("#message-message-1").getByText("The service uses port 8080.", { exact: true }),
  ).toBeVisible();
  await page.getByRole("link", { name: "Memory from this chat" }).click();
  await expect(page.getByText(/Memory citing chat/)).toContainText("chat-1");
  expect(documents()).toBe(1);
  expect(errors).toEqual([]);
});

for (const sourceNode of ["remote/one", "local"]) {
  test(`records on ${sourceNode} retain node identity and never refresh unasked`, async ({
    page,
  }) => {
    let calls = 0,
      title = "Saved preference";
    const requests: URL[] = [];
    // This machine reads a shared index, so a link to its records can name it.
    await page.route("**/api/chats**", (route) =>
      route.fulfill({ json: { local_node: "local", truncated: false, joined: true, chats: [] } }),
    );
    await page.route("**/api/records?**", (route) => {
      calls++;
      const url = new URL(route.request().url());
      requests.push(url);
      const fixture = recordFixture();
      return route.fulfill({
        json: {
          records: [
            {
              ...fixture,
              node_id: sourceNode,
              revisions: [
                {
                  ...fixture.revisions[0],
                  body: { ...fixture.revisions[0]?.body, statement: title },
                },
              ],
            },
          ],
          next_offset: null,
        },
      });
    });
    await page.route("**/api/record?**", (route) => {
      const params = new URL(route.request().url()).searchParams;
      expect(params.get("node")).toBe(sourceNode);
      return route.fulfill({ json: { ...recordFixture(), node_id: sourceNode } });
    });
    await page.route("**/api/view?**", (route) => {
      const params = new URL(route.request().url()).searchParams;
      expect(params.get("node")).toBe(sourceNode);
      expect(params.has("shared")).toBe(false);
      return route.fulfill({
        json: {
          messages: [{ id: "message-1", role: "user", content: "Source reply", ordinal: 0 }],
        },
      });
    });
    await page.route("**/api/chat?**", (route) => {
      const params = new URL(route.request().url()).searchParams;
      expect(params.get("node")).toBe(sourceNode);
      expect(params.has("shared")).toBe(false);
      return route.fulfill({
        json: {
          messages:
            params.get("offset") === "0"
              ? [{ id: "message-1", role: "user", content: "Source reply", ordinal: 0 }]
              : [],
        },
      });
    });
    await page.clock.install();
    await page.goto("/#/records?scope=all");
    const shared = records(page).getByRole("link", { name: "Saved preference" });
    await expect(page.getByText(/No matching records on this page/)).toHaveCount(0);
    await expect(shared).toBeVisible();
    expect(requests.at(-1)?.searchParams.has("shared")).toBe(false);
    title = "Changed remotely";
    const before = calls;
    await page.clock.fastForward(31_000);
    expect(calls).toBe(before);
    await expect(shared).toBeVisible();
    await expect(page.getByText("Changed remotely")).toHaveCount(0);
    await shared.click();
    expect(new URLSearchParams(new URL(page.url()).hash.split("?")[1]).get("node")).toBe(
      sourceNode,
    );
    await page.getByRole("link", { name: /Open the message/ }).click();
    await expect(
      page.locator("#message-message-1").getByText("Source reply", { exact: true }),
    ).toBeVisible();
    await page.getByRole("button", { name: "Chat actions", exact: true }).click();
    const download = page.waitForEvent("download");
    await page.getByRole("menuitem", { name: "Export to Markdown" }).click();
    expect((await download).suggestedFilename()).toContain(".md");
    await expect(page.getByRole("status").filter({ hasText: "Exported" })).toContainText(
      "Exported 1 messages",
    );
    const sent = requests.length;
    await page.getByRole("link", { name: "Memory from this chat" }).click();
    await expect.poll(() => requests.length).toBeGreaterThan(sent);
    expect(requests.at(-1)?.searchParams.get("node")).toBe(sourceNode);
    expect(requests.at(-1)?.searchParams.get("shared")).toBeNull();
  });
}

test("unavailable or forgotten records show an error instead of a cached conclusion", async ({
  page,
}) => {
  let forgotten = false;
  await page.route("**/api/chats**", (route) =>
    route.fulfill({ json: { local_node: "local", truncated: false, chats: [] } }),
  );
  await page.route("**/api/record?**", (route) =>
    forgotten
      ? route.fulfill({
          status: 400,
          json: { error: { message: "Record does not exist or was forgotten" } },
        })
      : route.fulfill({ json: recordFixture() }),
  );
  await page.goto("/#/record/preference-1");
  await expect(
    page.getByRole("heading", { name: "preference fixture on port 8080", exact: true }),
  ).toBeVisible();
  forgotten = true;
  await page.locator("#rail").getByRole("button", { name: "Check for updates" }).click();
  await expect(page.getByRole("alert")).toContainText("forgotten");
  await expect(
    page.getByRole("heading", { name: "preference fixture on port 8080", exact: true }),
  ).toHaveCount(0);
});

// The memory list is read once per address and cached for the life of the
// document (stableRead); the rail's Check for updates reads it again.
test("the memory list can be refreshed on request without reloading", async ({ page }) => {
  let statement = "First statement";
  const documents = documentLoads(page);
  await page.route("**/api/chats**", (route) =>
    route.fulfill({ json: { local_node: "local", truncated: false, chats: [] } }),
  );
  await page.route("**/api/records?**", (route) => {
    const fixture = recordFixture();
    return route.fulfill({
      json: {
        records: [
          {
            ...fixture,
            revisions: [
              { ...fixture.revisions[0], body: { ...fixture.revisions[0]?.body, statement } },
            ],
          },
        ],
        next_offset: null,
      },
    });
  });
  await page.goto("/#/records?");
  await expect(records(page).getByRole("link", { name: "First statement" })).toBeVisible();
  statement = "Second statement";
  await page.locator("#rail").getByRole("button", { name: "Check for updates" }).click();
  await expect(records(page).getByRole("link", { name: "Second statement" })).toBeVisible();
  expect(documents()).toBe(1);
});

test("the dashboard shows source machine names alongside memory filters", async ({ page }) => {
  const chat = (node: string) => ({
    chat_id: `chat-${node}`,
    node_id: node,
    provider: "codex",
    title: `On ${node}`,
  });
  await page.route("**/api/chats**", (route) =>
    route.fulfill({
      json: {
        local_node: "phone",
        truncated: false,
        chats: [chat("phone"), chat("desk")],
      },
    }),
  );
  await page.route("**/api/records?**", (route) =>
    route.fulfill({ json: { records: [], next_offset: null } }),
  );
  await page.goto("/#/records?");
  await page.locator(".context-scope .vw-b").click();
  const options = page.getByRole("menu", { name: "Show history from" }).getByRole("menuitemradio");
  await expect(options).toHaveText([/^\s*All machines/, /^\s*desk/, /^\s*phone/]);
  await expect(page.getByText(/This machine/)).toHaveCount(0);
});

/** Memories are ordered and paginated across all permitted machines by the service. */
async function serverMemories(page: Page): Promise<URLSearchParams[]> {
  await page.route("**/api/chats**", (route) =>
    route.fulfill({ json: { local_node: "laptop", truncated: false, chats: [] } }),
  );
  const asked: URLSearchParams[] = [];
  await page.route("**/api/records?**", (route) => {
    const params = new URL(route.request().url()).searchParams;
    asked.push(params);
    if (params.get("offset") === "20" || params.get("node") === "laptop")
      return route.fulfill({ json: { records: [], next_offset: null } });
    return route.fulfill({
      json: { records: [{ ...recordFixture(), node_id: "xenia" }], next_offset: 20 },
    });
  });
  return asked;
}

test("the overview shows memories from every permitted machine", async ({ page }) => {
  await serverMemories(page);
  await page.goto("/#/");
  const section = page.locator("section").filter({ hasText: "Recent memories" });
  await expect(section.locator("a").nth(1)).toBeVisible();
  await expect(section.getByText(/Nothing saved yet/)).toHaveCount(0);
});

test("memory pagination retains its machine filter", async ({ page }) => {
  const asked = await serverMemories(page);
  await page.goto("/#/records?scope=node%3Axenia");
  await expect(page.getByRole("region", { name: "Memory" }).locator("a").first()).toBeVisible();
  await page.getByRole("button", { name: /next/i }).click();
  await expect(page).toHaveURL(/offset=20/);
  await expect.poll(() => asked.at(-1)?.get("offset")).toBe("20");
  expect(asked.at(-1)?.get("node")).toBe("xenia");
  expect(asked.at(-1)?.has("shared")).toBe(false);
  expect(asked.at(-1)?.has("cursor_node")).toBe(false);
  await page.goto("/#/records?scope=node%3Alaptop");
  await expect(page.getByText(/No memory matches these filters/)).toBeVisible();
  expect(asked.at(-1)?.get("node")).toBe("laptop");
});

test("the memory kinds' highlight slides from the last kind to the one chosen", async ({
  page,
}) => {
  await page.route("**/api/records?**", (route) =>
    route.fulfill({ json: { records: [], next_offset: null } }),
  );
  await page.goto("/");
  await followRail(page, "Memory");
  const kind = (name: string) => kindNav(page).getByRole("link", { name, exact: true });
  const highlight = kindNav(page).locator(".seg-on");
  const left = (locator: typeof highlight) =>
    locator.evaluate((element) => element.getBoundingClientRect().left);
  const running = () => highlight.evaluate((element) => element.getAnimations().length);

  // It starts in place under "All", without moving there.
  await expect(kindNav(page)).toHaveAttribute("data-sliding", "");
  expect(await running()).toBe(0);
  expect(await left(highlight)).toBeCloseTo(await left(kind("All")), 1);

  // Each kind is a link that draws the page again; the new page's highlight
  // still starts where the last one stood. Stretched, to stop it half-way.
  await page.addStyleTag({ content: ".mem-seg .seg-on { transition-duration: 20s !important; }" });
  await kind("Preferences").click();
  await expect(kind("Preferences")).toHaveAttribute("aria-current", "page");
  await expect.poll(running).toBeGreaterThan(0);
  await highlight.evaluate((element) => {
    for (const animation of element.getAnimations()) {
      animation.pause();
      animation.currentTime = 10_000;
    }
  });
  expect(await left(highlight)).toBeGreaterThan(await left(kind("All")));
  expect(await left(highlight)).toBeLessThan(await left(kind("Preferences")));
  await highlight.evaluate((element) => {
    for (const animation of element.getAnimations()) animation.finish();
  });
  expect(await left(highlight)).toBeCloseTo(await left(kind("Preferences")), 1);
});

test("memory can be listed as it stood on an earlier day, by agent, with when each record held", async ({
  page,
}) => {
  const asked: URLSearchParams[] = [];
  const held = {
    ...recordFixture(),
    node_id: "local",
    valid_from: Date.UTC(2023, 2, 4, 12),
    valid_until: Date.UTC(2023, 10, 18, 12),
    agent: "codex",
  };
  await page.route("**/api/chats**", (route) =>
    route.fulfill({ json: { local_node: "local", truncated: false, chats: [] } }),
  );
  await page.route("**/api/insights/time-zone**", (route) =>
    route.fulfill({ json: { time_zone: "UTC", source: "configured" } }),
  );
  await page.route("**/api/records?**", (route) => {
    asked.push(new URL(route.request().url()).searchParams);
    return route.fulfill({ json: { records: [held], next_offset: null } });
  });
  await page.route("**/api/record?**", (route) => route.fulfill({ json: held }));
  await page.goto("/#/records?");
  const filters = page.getByRole("form", { name: "Memory filters" });
  await filters.getByRole("button", { name: "any agent" }).click();
  await page.getByRole("menuitemradio", { name: "Codex" }).click();
  await filters.getByRole("button", { name: "as it stands today" }).click();
  // The first day offered is the end of last month in the home time zone.
  const day = page.getByRole("menuitemradio").nth(1);
  const name = (await day.textContent())?.trim() ?? "";
  await day.click();
  // A past day shows what held then whatever its status now, so status goes.
  await expect(filters.getByRole("button", { name: "any status" })).toHaveCount(0);
  await filters.getByRole("button", { name: "Apply filters" }).click();
  await expect(page.getByRole("note")).toContainText(`Showing what held on ${name}`);
  const last = asked.at(-1);
  expect(last?.get("agent")).toBe("codex");
  const at = new Date(Number(last?.get("as_of")));
  // The last millisecond of a month, in UTC here.
  expect(new Date(at.getTime() + 1).getUTCDate()).toBe(1);
  expect(new Date(at.getTime() + 1).getUTCHours()).toBe(0);
  await expect(page.getByRole("complementary", { name: "Selected memory" })).toContainText(
    "Mar 4 to Nov 18, 2023",
  );
  await records(page).getByRole("link").first().click();
  await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
  await expect(page.getByText("Mar 4 to Nov 18, 2023")).toBeVisible();
});
