<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { expect, userEvent, within } from "storybook/test";
import { reflectionContext } from "../demo/reflection";
import { reportPage } from "../demo/reportPage";
import type { QuestionSection } from "../lib/reportDocuments";
import { install } from "../lib/transport";
import { storyQuestionAnswer } from "../stories/fixtures";
import ReportQuestion from "./ReportQuestion.svelte";

const period = { start: "2026-11-01T00:00:00Z", end: "2026-12-01T00:00:00Z", time_zone: "UTC" };
const page = reportPage(reflectionContext(period), null, { month: "2026-11-01", time_zone: "UTC" });
const section: QuestionSection = {
  type: "question",
  id: "question",
  question: "Where did I get stuck this month?",
  period: "report",
  enabled: true,
  width: "normal",
};
const live = {
  data: {
    before: () =>
      install(() =>
        Promise.resolve(
          new Response(
            new ReadableStream<Uint8Array>({
              start(controller) {
                controller.enqueue(
                  new TextEncoder().encode(
                    `data: ${JSON.stringify({
                      type: "progress",
                      snapshot: {
                        phase: "writing",
                        interpretation: section.question,
                        steps: [
                          {
                            id: "notes",
                            method: "facts",
                            state: { state: "finished", result: "done" },
                          },
                          { id: "claims", method: "extract", state: { state: "running" } },
                        ],
                        parts: storyQuestionAnswer().parts,
                      },
                    })}\n\n`,
                  ),
                );
              },
            }),
            { headers: { "Content-Type": "text/event-stream" } },
          ),
        ),
      ),
  },
};
const { Story } = defineMeta({
  title: "Blocks/ReportQuestion",
  component: ReportQuestion,
  args: { page, section, mashy: true },
});
const start = async ({ canvasElement }: { canvasElement: HTMLElement }) => {
  const canvas = within(canvasElement);
  await userEvent.click(canvas.getByRole("button", { name: "Answer" }));
  await expect(canvas.getByLabelText("Question steps")).toHaveTextContent(/extract · running/);
  await expect(canvas.getByRole("button", { name: "Stop" })).toBeVisible();
};
</script>

<Story name="Ready" />
<Story name="Mashy unavailable" args={{ mashy: false }} />
<Story name="Streaming" parameters={live} play={start} />
<Story name="Streaming phone" parameters={live} play={start} tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
