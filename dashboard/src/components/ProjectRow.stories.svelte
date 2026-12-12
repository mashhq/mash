<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import type { Project } from "../lib/projects";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { now, projectNamed } from "../stories/fixtures";
import ProjectRow from "./ProjectRow.svelte";

// One project on the Projects page: its tile, name, chats and memories,
// machines and when it was last active.
const billing = projectNamed("billing-service");
const infra = projectNamed("infra");
// Made up in the demo's world: a repository whose memory is all that is in view.
const memoryOnly: Project = {
  key: "github.com/harbor-goods/docs",
  name: "docs",
  colour: "chart-5",
  icon: "book-open",
  aliases: [],
  chats: 0,
  records: 3,
};
const { Story } = defineMeta({
  title: "Blocks/ProjectRow",
  component: ProjectRow,
  args: { key: billing.group.key, group: billing.group, project: billing.project, now },
});
</script>

<Story name="Default" asChild>
  <div class="card pad0 list"><ProjectRow key={billing.group.key} group={billing.group} project={billing.project} {now} /></div>
</Story>

<Story name="States" asChild>
  <Cases>
    <Case label="named and styled"><div class="card pad0 list"><ProjectRow key={billing.group.key} group={billing.group} project={billing.project} {now} /></div></Case>
    <Case label="nothing chosen" note="a repository nobody named or styled"><div class="card pad0 list"><ProjectRow key={infra.group.key} group={infra.group} project={infra.project} {now} /></div></Case>
    <Case label="memory only" note="no chats in view"><div class="card pad0 list"><ProjectRow key={memoryOnly.key} project={memoryOnly} {now} /></div></Case>
  </Cases>
</Story>
