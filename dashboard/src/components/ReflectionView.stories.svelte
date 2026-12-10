<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import {
  reflectionChoices,
  reflectionCurrent,
  reflectionNone,
  reflectionPeriod,
  reflectionSqlFacts,
  reflectionStale,
  reflectionWriting,
  runtimeMissingMessage,
} from "../stories/reflectionFixtures";
import ReflectionView from "./ReflectionView.svelte";

// "Your month", whole, in each state the page can be in.
const noop = () => undefined;
const { Story } = defineMeta({
  title: "Blocks/ReflectionView",
  component: ReflectionView,
  args: {
    period: reflectionPeriod,
    choices: reflectionChoices,
    reflection: reflectionCurrent,
    mashy: false,
    lazyCharts: false,
    onperiod: noop,
    onwrite: noop,
    onrefresh: noop,
  },
});
</script>

<Story name="Written" />
<Story name="Written phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
<Story name="Writing" args={{ reflection: reflectionWriting, mashy: true }} />
<Story name="Writing phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} args={{ reflection: reflectionWriting, mashy: true }} />
<Story name="Not written" args={{ reflection: reflectionNone, mashy: false }} />
<Story name="Not written phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} args={{ reflection: reflectionNone }} />
<Story name="Stale" args={{ reflection: reflectionStale, mashy: true }} />
<Story name="Without the runtime" args={{ reflection: null, facts: reflectionSqlFacts, runtimeMissing: runtimeMissingMessage }} />
<Story name="Without the runtime phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} args={{ reflection: null, facts: reflectionSqlFacts, runtimeMissing: runtimeMissingMessage }} />
