<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { healthStates } from "../stories/health";
import IssueCard from "./IssueCard.svelte";

// One thing to do: what is wrong in a sentence, then the one fix, as a
// command, a step, a page or (drawn by the page that can do it) a button.
const issues = healthStates.several.flatMap((area) => area.issues);
const { Story } = defineMeta({ title: "Blocks/IssueCard", component: IssueCard });
</script>

<Story name="Each kind of fix" asChild>
  <Cases width={560}>
    {#each issues as issue (issue.id)}
      <Case label={issue.fix.kind}><IssueCard {issue} /></Case>
    {/each}
    <Case label="link">
      <IssueCard issue={{ id: "setup", tone: "warn", text: "Mash is not set up on this machine yet.", fix: { kind: "link", href: "#/setup", label: "Set it up" } }} />
    </Case>
  </Cases>
</Story>
