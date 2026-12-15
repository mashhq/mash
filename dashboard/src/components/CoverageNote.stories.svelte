<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import CoverageNote from "./CoverageNote.svelte";

// The quiet line under a result whose chats lack a derived field.
const partial = [
  {
    field: "sessions",
    chats: 1650,
    current: 1480,
    stale: 20,
    missing: 150,
    excluded: 0,
    failed: 0,
  },
];
const complete = [
  { field: "sessions", chats: 1650, current: 1650, stale: 0, missing: 0, excluded: 0, failed: 0 },
];
const { Story } = defineMeta({
  title: "Blocks/CoverageNote",
  component: CoverageNote,
  args: { coverage: partial },
});
</script>

<Story name="Default" />

<Story name="States" asChild>
  <Cases width={480}>
    <Case label="some chats not derived yet"><CoverageNote coverage={partial} /></Case>
    <Case label="every chat current (shows nothing)"><CoverageNote coverage={complete} /></Case>
  </Cases>
</Story>
