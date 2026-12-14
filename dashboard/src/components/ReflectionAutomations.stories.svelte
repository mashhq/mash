<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { reflectionCurrent } from "../stories/reflectionFixtures";
import ReflectionAutomations from "./ReflectionAutomations.svelte";

// "You keep asking for this": repeats Mash counted, each with a draft to copy.
const context = reflectionCurrent.context;
const automations = reflectionCurrent.writeup?.automations ?? [];
const script = automations.map((item) => ({
  ...item,
  instruction: "Count the lines of code",
  times: 6,
  chats: 4,
  automation: {
    kind: "script" as const,
    title: "A shell script that counts",
    detail: "One command the agent can run instead of being asked to count by hand.",
    draft: `#!/usr/bin/env sh\nset -eu\n# Lines of code by language\nroot="\${1:-.}"\nif command -v tokei >/dev/null 2>&1; then\n  tokei "$root" --sort code\nfi\n`,
  },
}));
const four = [...automations, ...script, ...automations, ...script].slice(0, 4);
const { Story } = defineMeta({
  title: "Blocks/ReflectionAutomations",
  component: ReflectionAutomations,
  args: { automations, context },
});
</script>

<Story name="Default" />
<Story name="Shell draft" args={{ automations: script }} />

<Story name="States" asChild>
  <Cases width={560}>
    <Case label="an AGENTS.md rule"><ReflectionAutomations {automations} {context} /></Case>
    <Case label="written before icons, with no model to match them: the section's plain glyph"><ReflectionAutomations automations={automations.map((item) => ({ ...item, icon: null }))} {context} /></Case>
    <Case label="messages open"><ReflectionAutomations {automations} {context} opened={[0]} /></Case>
    <Case label="two items, a script among them"><ReflectionAutomations automations={[...automations, ...script]} {context} /></Case>
    <Case label="four items, two shown"><ReflectionAutomations automations={four} {context} /></Case>
    <Case label="four items, shown whole"><ReflectionAutomations automations={four} {context} expanded /></Case>
  </Cases>
</Story>

<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
