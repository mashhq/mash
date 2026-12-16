<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { storyEstimate } from "../stories/fixtures";
import AnnotateDialog from "./AnnotateDialog.svelte";

// The estimate before an annotation run; nothing is sent until the button
// that names the number of chats is pressed. A line says what the run does
// of topics after its chats: groups them again, places new phrases, or why
// it cannot.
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
<Story name="Grouping topics" args={{ estimating: { state: "ready", estimate: storyEstimate({ topics: { phrases: 412, unplaced: 64, expected: 133, rebuild: true, topics: 56, requests: 9, input_tokens: 21_400, output_tokens: 4_300 }, subjects: { phrases: 230, unplaced: 30, expected: 114, rebuild: true, topics: 344, requests: 9, input_tokens: 4_100, output_tokens: 6_900 } }) } }} />
<Story name="Only topics to group" args={{ estimating: { state: "ready", estimate: storyEstimate({ to_annotate: 0, excluded: 0, current: 46, chapters: 0, input_tokens: 21_400, output_tokens: 4_300, cost_usd: 0.02, topics: { phrases: 412, unplaced: 0, expected: 0, rebuild: true, topics: 46, requests: 8, input_tokens: 21_400, output_tokens: 4_300 } }) } }} />
<Story name="Topics without the search model" args={{ estimating: { state: "ready", estimate: storyEstimate({ topics: { phrases: 0, unplaced: 0, expected: 133, rebuild: false, topics: 0, requests: 0, input_tokens: 0, output_tokens: 0, unavailable: "Grouping topics needs the search model on the Mash service: install it with `mash models install` and give the service its models directory (see Topics in the Insights guide)." } }) } }} />
<Story name="Not set up" args={{ estimating: { state: "failed", message: "Annotation is not set up for this group: the service's configuration needs an [annotation] table that names the model service and this group." } }} />
<Story name="Refused" args={{ failure: "The selection changed since its estimate. Estimate again before starting." }} />
