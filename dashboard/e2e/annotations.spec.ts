import { expect } from "@playwright/test";
import { route, test } from "./routes";

// Beside a chat: the notes a model wrote of it when the person had it
// annotated, each leading to the message it rests on; and Annotate, which
// shows an estimate first and starts a run only when confirmed. Without the
// service's annotation set up, nothing is offered. Where the dashboard takes
// the person's decisions, a note can be corrected, against the notes' revision.
const length = 60;
const message = (index: number) => ({
  id: `m${index}`,
  ordinal: index,
  role: index % 2 ? "assistant" : "user",
  content: `Message number ${index}. ${"A line of ordinary text. ".repeat(6)}`,
  created_at: Date.UTC(2026, 11, 9, 13, 0) + index * 60_000,
});
const fact = (
  claim: { readonly facet: string; readonly [field: string]: string },
  message_id: string,
  statement: string,
) => ({
  claim,
  message_id,
  statement,
  quote: "Message number",
});
const annotation = {
  annotator: "chat_facets",
  annotator_version: 2,
  model: "fixture/model",
  state: "current",
  written_at: Date.UTC(2026, 11, 9, 15, 0),
  source: "model",
  revision: "notes-1",
  facts: [
    fact({ facet: "goal", category: "fix_bug" }, "m2", "The person asked to fix sign-out."),
    fact({ facet: "outcome", value: "done" }, "m41", "The fix shipped."),
    fact({ facet: "friction" }, "m21", "The first fix was undone."),
    fact({ facet: "choice", kind: "technology", subject: "jose" }, "m4", "The person chose jose."),
    fact({ facet: "topic", phrase: "sign-out tokens" }, "m2", "sign-out tokens"),
  ],
};
// Where its topic phrase was grouped, broadest first.
const topics = [
  {
    phrase: "sign-out tokens",
    path: [
      { id: "a1b2c3d4e5f60718", level: 1, title: "Accounts" },
      { id: "0f1e2d3c4b5a6978", level: 0, title: "Session tokens" },
    ],
  },
];
const run = (state: string, done: number) => ({
  id: "run-1",
  state,
  annotator: "chat_facets",
  annotator_version: 1,
  model: "fixture/model",
  service: "models.example.com",
  started_at: Date.now(),
  planned: 1,
  done,
  failed: 0,
  excluded: 0,
  chapters_planned: 0,
  chapters_done: 0,
  estimated_input_tokens: 3_100,
  estimated_output_tokens: 900,
  input_tokens: done * 2_800,
  output_tokens: done * 700,
});

test.beforeEach(async ({ page }) => {
  await route(page, "**/api/records?**", (r) =>
    r.fulfill({ json: { records: [], next_offset: null } }),
  );
  await route(page, "**/api/chats**", (r) =>
    r.fulfill({
      json: {
        local_node: "local",
        truncated: false,
        chats: [
          {
            chat_id: "long",
            node_id: "local",
            provider: "codex",
            title: "long fixture chat",
            project: "/work/project",
            updated_at: Date.now(),
          },
        ],
      },
    }),
  );
  await route(page, "**/api/chat?**", (r) => {
    const url = new URL(r.request().url());
    const offset = Number(url.searchParams.get("offset"));
    const end = Math.min(length, offset + Number(url.searchParams.get("limit")));
    r.fulfill({
      json: {
        message_count: length,
        messages: Array.from({ length: Math.max(0, end - offset) }, (_, i) => message(offset + i)),
      },
    });
  });
  await route(page, "**/api/view?**", (r) => {
    const at = Number((new URL(r.request().url()).searchParams.get("id") ?? "m0").slice(1));
    const from = Math.max(0, at - 25);
    r.fulfill({
      json: {
        messages: Array.from({ length: Math.min(length, at + 26) - from }, (_, i) =>
          message(from + i),
        ),
      },
    });
  });
});

test("a chat's notes lead to their messages, and Annotate estimates before it starts", async ({
  page,
}) => {
  let started = false;
  const sent: { path: string; body: unknown }[] = [];
  await route(page, "**/api/annotations/run**", (r) =>
    r.fulfill({ json: started ? { enabled: true, run: run("finished", 1) } : { enabled: true } }),
  );
  await route(page, "**/api/annotations/chat?**", (r) =>
    r.fulfill({ json: { chat_id: "long", annotation, topics } }),
  );
  await route(page, "**/api/annotations/estimate", (r) => {
    sent.push({ path: "estimate", body: r.request().postDataJSON() });
    r.fulfill({
      json: {
        token: "estimate-1",
        annotator: "chat_facets",
        annotator_version: 1,
        model: "fixture/model",
        service: "models.example.com",
        selected: 1,
        to_annotate: 1,
        current: 0,
        failed_before: 0,
        excluded: 0,
        input_tokens: 3_100,
        output_tokens: 900,
        chapters: 0,
        chapters_kept: 0,
        note_input_tokens: 0,
        note_output_tokens: 0,
        cost_usd: 0.002,
        run_limit: 200,
        month_used: 0,
        topics: {
          phrases: 6,
          unplaced: 0,
          expected: 3,
          rebuild: false,
          topics: 0,
          requests: 0,
          input_tokens: 0,
          output_tokens: 0,
        },
      },
    });
  });
  await route(page, "**/api/annotations/start", (r) => {
    sent.push({ path: "start", body: r.request().postDataJSON() });
    started = true;
    r.fulfill({ json: { enabled: true, run: run("running", 0) } });
  });
  await page.goto("/#/chat/long");
  const notes = page.locator("summary").filter({ hasText: "Fix a bug · done · 1 snag · 1 choice" });
  await expect(notes).toBeVisible();
  await notes.click();
  await page.getByRole("link", { name: /The first fix was undone/ }).click();
  await expect(page.locator("#message-m21")).toBeInViewport();
  await expect(
    page.getByRole("link", { name: /Accounts › Session tokens sign-out tokens/ }),
  ).toBeVisible();

  await page.getByRole("button", { name: "Annotate" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("1 chat to models.example.com, about 4k tokens, under $0.01");
  await expect(dialog).toContainText(
    "New topic phrases join the topics there are, without a request.",
  );
  // Nothing starts until the estimate is confirmed.
  expect(sent.map((entry) => entry.path)).toEqual(["estimate"]);
  expect(sent[0]?.body).toEqual({
    chats: [{ id: "long", node: "local" }],
    retry_failed: false,
    token: null,
  });
  await dialog.getByRole("button", { name: "Annotate 1 chat" }).click();
  await expect(dialog).toHaveCount(0);
  expect(sent[1]).toEqual({
    path: "start",
    body: { chats: [{ id: "long", node: "local" }], retry_failed: false, token: "estimate-1" },
  });
});

test("without the service's annotation set up, nothing is offered", async ({ page }) => {
  await route(page, "**/api/annotations/run**", (r) => r.fulfill({ json: { enabled: false } }));
  await route(page, "**/api/annotations/chat?**", (r) => r.fulfill({ json: { chat_id: "long" } }));
  await page.goto("/#/chat/long");
  await expect(page.locator("#message-m59")).toBeInViewport();
  await expect(page.getByText("Notes on this chat")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Annotate" })).toHaveCount(0);
});

test("a note is corrected against the notes as the page read them", async ({ page }) => {
  const sent: unknown[] = [];
  let shown: typeof annotation = annotation;
  // A dashboard on the machine itself, which takes the person's decisions.
  await route(page, "**/api/services/settings", (r) =>
    r.fulfill({
      json: {
        path: "/fixture/config.toml",
        revision: "r1",
        editable: true,
        agents: { codex: { indexed: true, roots: ["/fixture/codex"] } },
        since_days: null,
        memory_capture: true,
        hide_credentials: { output: true, publication: true },
        home_time_zone: { time_zone: "UTC", source: "machine" },
      },
    }),
  );
  await route(page, "**/api/annotations/run**", (r) => r.fulfill({ json: { enabled: true } }));
  await route(page, "**/api/annotations/chat?**", (r) =>
    r.fulfill({ json: { chat_id: "long", annotation: shown } }),
  );
  await route(page, "**/api/annotations/correct", (r) => {
    const body = r.request().postDataJSON() as { revision: string; operation_id: string };
    sent.push(body);
    if (body.revision !== shown.revision) {
      r.fulfill({
        status: 409,
        json: {
          error: { kind: "conflict", message: "The notes changed since this page read them." },
        },
      });
      return;
    }
    shown = {
      ...annotation,
      source: "person",
      revision: "notes-2",
      facts: annotation.facts.map((fact) =>
        fact.claim.facet === "outcome"
          ? { ...fact, claim: { facet: "outcome", value: "abandoned" } }
          : fact,
      ),
    };
    r.fulfill({
      json: {
        operation_id: body.operation_id,
        revision: "notes-2",
        chat_id: "long",
        annotation: shown,
      },
    });
  });
  await page.goto("/#/chat/long");
  await page.locator("summary").filter({ hasText: "Fix a bug · done" }).click();
  await page.getByRole("button", { name: "Correct this outcome" }).click();
  await page.getByRole("menuitemradio", { name: "Abandoned" }).click();
  await expect(page.locator("summary").filter({ hasText: "Fix a bug · abandoned" })).toBeVisible();
  await expect(page.getByText("Corrected by you.")).toBeVisible();
  expect(sent).toEqual([
    {
      operation_id: expect.any(String),
      id: "long",
      node: "local",
      revision: "notes-1",
      correction: { kind: "outcome", value: "abandoned" },
    },
  ]);
  // A page that read the notes before a change elsewhere is refused and reads them again.
  shown = { ...shown, revision: "notes-3" };
  await page.getByRole("button", { name: "Correct this snag" }).click();
  await page.getByRole("menuitem", { name: "Does not hold" }).click();
  await expect(page.getByRole("alert")).toContainText(
    "The notes changed since this page read them.",
  );
  expect(sent).toHaveLength(2);
});
