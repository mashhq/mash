<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { storyRun } from "../stories/fixtures";
import AnnotateRun from "./AnnotateRun.svelte";

// An annotation run as one quiet line, by state.
const { Story } = defineMeta({
  title: "Blocks/AnnotateRun",
  component: AnnotateRun,
  args: { run: storyRun(), oncancel: () => {} },
});
</script>

<Story name="Running" />

<Story name="States" asChild>
  <Cases>
    <Case label="running" note="how far it got, with a way to stop it"><AnnotateRun run={storyRun()} oncancel={() => {}} /></Case>
    <Case label="cancelling"><AnnotateRun run={storyRun()} cancelling oncancel={() => {}} /></Case>
    <Case label="finished" note="what it did and spent"><AnnotateRun run={storyRun({ state: "finished", done: 37, cost_usd: 0.29, finished_at: Date.UTC(2026, 11, 9, 13, 41) })} /></Case>
    <Case label="cancelled"><AnnotateRun run={storyRun({ state: "cancelled" })} /></Case>
    <Case label="stopped" note="the model service failed; nothing was retried"><AnnotateRun run={storyRun({ state: "stopped", message: "The model service needs more credits. Nothing was kept, and it was not retried." })} /></Case>
    <Case label="interrupted"><AnnotateRun run={storyRun({ state: "interrupted" })} /></Case>
  </Cases>
</Story>
