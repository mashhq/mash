<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { usageEvidenceResult } from "../stories/fixtures";
import UsageEvidence from "./UsageEvidence.svelte";

const { Story } = defineMeta({
  title: "Blocks/UsageEvidence",
  component: UsageEvidence,
  args: { result: usageEvidenceResult },
});
</script>
<Story name="Conversations" />
<Story name="Empty" args={{ result: { ...usageEvidenceResult, rows: [] } }} />
<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
