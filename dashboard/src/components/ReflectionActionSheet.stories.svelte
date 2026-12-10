<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { actionSheet } from "../lib/reflectionActions";
import { reflectionCurrent } from "../stories/reflectionFixtures";
import ReflectionActionSheet from "./ReflectionActionSheet.svelte";

// A fix's action as a sheet: its text and the prompt that hands it to an
// agent, which asks before it saves or edits anything.
const context = reflectionCurrent.context;
const friction = reflectionCurrent.writeup?.frictions[0];
const sheets = (friction?.fix.actions ?? []).map((action) =>
  actionSheet(action, context, friction?.evidence ?? []),
);
const { Story } = defineMeta({
  title: "Blocks/ReflectionActionSheet",
  component: ReflectionActionSheet,
  args: { sheet: sheets[0] ?? null, open: true },
});
</script>

<Story name="Memory" tags={["screen"]} />
<Story name="Skill, editable and downloadable" tags={["screen"]} args={{ sheet: sheets[1] ?? null }} />
<Story name="AGENTS.md" tags={["screen"]} args={{ sheet: sheets[2] ?? null }} />
<Story name="Phone" tags={["phone", "screen"]} globals={{ viewport: { value: "phone" } }} args={{ sheet: sheets[2] ?? null }} />
