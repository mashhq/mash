<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Insights from "../../components/Insights.svelte";

const { Story } = defineMeta({
  title: "Pages/Insights",
  component: Insights,
  args: { params: "" },
});
</script>
<Story name="Your month" />
<Story name="Your month phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
<Story name="Memory" args={{ params: "tab=memory" }} />
<Story name="Memory phone" args={{ params: "tab=memory" }} tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
<Story name="Overview" args={{ params: "tab=overview" }} />
<Story name="Usage" args={{ params: "tab=usage" }} />
<Story name="Usage phone" args={{ params: "tab=usage" }} tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
<Story name="Server unavailable" parameters={{ data: { answers: { "/api/insights/status": { available: false, message: "The Mash server could not be reached. Check the connection and try again." } } } }} />
<Story name="Explore" args={{ params: "tab=explore" }} />
<Story name="Themes" args={{ params: "tab=themes" }} />
<Story name="Project timeline" args={{ params: "tab=timeline" }} />
<Story name="Project timeline phone" args={{ params: "tab=timeline" }} tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
<Story name="Themes phone" args={{ params: "tab=themes" }} tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
<Story name="Saved reports" args={{ params: "tab=saved" }} />
<Story name="Repeated instructions" args={{ params: "report=repeated-instructions" }} />
<Story name="Open questions" args={{ params: "report=open-questions" }} />
<Story name="Model assistance off" args={{ params: "report=experiments" }} />
<Story name="Phone" args={{ params: "tab=overview" }} tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
