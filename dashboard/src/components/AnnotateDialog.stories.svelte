<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { storyEstimate } from "../stories/fixtures";
import AnnotateDialog from "./AnnotateDialog.svelte";

// The estimate before an annotation run; nothing is sent until the button
// that names the number of chats is pressed.
const { Story } = defineMeta({
  title: "Blocks/AnnotateDialog",
  component: AnnotateDialog,
  args: {
    open: true,
    estimating: { state: "ready", estimate: storyEstimate() },
    onstart: () => {},
  },
});
</script>

<Story name="Ready" />
<Story name="Estimating" args={{ estimating: { state: "loading" } }} />
<Story name="Tokens only" args={{ estimating: { state: "ready", estimate: storyEstimate({ cost_usd: null, service: "127.0.0.1" }) } }} />
<Story name="Failed before" args={{ estimating: { state: "ready", estimate: storyEstimate({ failed_before: 4 }) } }} />
<Story name="Over the run limit" args={{ estimating: { state: "ready", estimate: storyEstimate({ to_annotate: 260, run_limit: 200 }) } }} />
<Story name="Not set up" args={{ estimating: { state: "failed", message: "Annotation is not set up for this group: the service's configuration needs an [annotation] table that names the model service and this group." } }} />
<Story name="Refused" args={{ failure: "The selection changed since its estimate. Estimate again before starting." }} />
