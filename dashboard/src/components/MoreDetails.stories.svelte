<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import MoreDetails from "./MoreDetails.svelte";

// The one disclosure an area keeps the rest behind, closed and open.
const { Story } = defineMeta({ title: "Blocks/MoreDetails", component: MoreDetails });
</script>

<Story name="Closed and open" asChild>
  <Cases width={480}>
    <Case label="closed"><MoreDetails><p class="meta">Checked just now by build 1a2b3c4d.</p></MoreDetails></Case>
    <Case label="open">
      <MoreDetails open>
        <p class="meta">Process inventory covers registered MCP and watcher processes for this configuration.</p>
        <p class="meta">Checked just now by build 1a2b3c4d.</p>
      </MoreDetails>
    </Case>
  </Cases>
</Story>
