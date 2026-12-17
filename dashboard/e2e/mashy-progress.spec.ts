import { expect, test } from "@playwright/test";

test("Mashy shows question steps and replaces provisional parts before keeping its answer", async ({
  page,
}) => {
  await page.route("**/api/assistant**", (route) =>
    route.fulfill({ json: { enabled: true, model: "test/model" } }),
  );
  // Hold a real browser ReadableStream open so assertions happen before the
  // terminal event, rather than after a buffered route.fulfill response.
  await page.addInitScript(() => {
    const fetch = window.fetch.bind(window);
    window.fetch = (input, init) => {
      if (String(input) !== "/api/assistant" || init?.method !== "POST") return fetch(input, init);
      let cleanup = () => {};
      const body = new ReadableStream<Uint8Array>({
        start(controller) {
          const receive = (event: Event) => {
            if (!(event instanceof CustomEvent)) return;
            controller.enqueue(
              new TextEncoder().encode(`data: ${JSON.stringify(event.detail)}\n\n`),
            );
          };
          window.addEventListener("mash-test-answer", receive);
          cleanup = () => window.removeEventListener("mash-test-answer", receive);
        },
        cancel() {
          cleanup();
        },
      });
      return Promise.resolve(
        new Response(body, { headers: { "Content-Type": "text/event-stream" } }),
      );
    };
  });
  const ready = page.waitForResponse((response) => response.url().includes("/api/assistant"));
  await page.goto("/");
  await ready;
  await page.getByRole("button", { name: "Open Mashy" }).click();
  const mashy = page.getByRole("region", { name: "Mashy" });
  const send = async (event: unknown) =>
    page.evaluate((detail) => {
      window.dispatchEvent(new CustomEvent("mash-test-answer", { detail }));
    }, event);
  await mashy.getByLabel("Ask Mashy about your past chats").fill("What did we decide?");
  await mashy.getByRole("button", { name: "Send", exact: true }).click();
  await expect(mashy.getByRole("status")).toHaveText("Searching your history…");
  const snapshot = {
    phase: "running",
    interpretation: "Demo decisions",
    steps: [
      { id: "notes", method: "memory", state: { state: "finished", result: "done" } },
      { id: "counts", method: "measure", state: { state: "running" } },
    ],
    parts: [
      {
        text: "Use the demo port.",
        rung: 0,
        figures: [],
        citations: [{ source_id: "e1", chat_id: "demo", message_id: "m1" }],
      },
    ],
  };
  await send({ type: "question_progress", snapshot });
  await expect(mashy.getByLabel("Question steps")).toContainText("memory · done");
  await expect(mashy.getByLabel("Question steps")).toContainText("measure · running");
  await expect(mashy.getByText("Use the demo port.", { exact: false })).toBeVisible();
  await expect(mashy.getByRole("link", { name: "1", exact: true })).toHaveAttribute(
    "href",
    /message=m1/,
  );
  await send({ type: "question_progress", snapshot: { ...snapshot, phase: "writing", parts: [] } });
  await expect(mashy.getByText("Use the demo port.", { exact: false })).toHaveCount(0);
  await send({ type: "question_progress", snapshot });
  await expect(mashy.getByText("Use the demo port.", { exact: false })).toBeVisible();
  await send({ type: "text", delta: "The final decision was to use the demo port." });
  await expect(mashy.getByLabel("Answer progress")).toHaveCount(0);
  await send({ type: "done", partial: false });
  await expect(
    mashy.getByText("The final decision was to use the demo port.", { exact: true }),
  ).toBeVisible();
  await expect(mashy.getByText("Answer in progress", { exact: true })).toHaveCount(0);
  await mashy.getByLabel("Ask Mashy about your past chats").fill("And next?");
  await mashy.getByRole("button", { name: "Send", exact: true }).click();
  await expect(mashy.getByRole("status")).toHaveText("Searching your history…");
  await send({ type: "question_progress", snapshot });
  await expect(mashy.getByText("Answer in progress", { exact: true })).toBeVisible();
  await mashy.getByRole("button", { name: "Stop", exact: true }).click();
  await expect(mashy.getByText("Answer in progress", { exact: true })).toHaveCount(0);
  await expect(mashy.getByText("Stopped", { exact: true })).toBeVisible();
});
