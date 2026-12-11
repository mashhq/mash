<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { defaultUsageFilters } from "../lib/usageState";
import { catalog } from "../stories/fixtures";
import UsageFilters from "./UsageFilters.svelte";

const filters = defaultUsageFilters("UTC");
const { Story } = defineMeta({
  title: "Blocks/UsageFilters",
  component: UsageFilters,
  args: {
    question: "usage",
    filters,
    timeZone: "UTC",
    projects: [...new Set(catalog.all.map((chat) => chat.project).filter(Boolean))],
    machines: [...new Set(catalog.all.map((chat) => chat.machine))],
    onchange: () => {},
    onquestion: () => {},
    onreset: () => {},
  },
});
</script>
<Story name="All history" />
<Story name="Selected filters" args={{ filters: { ...filters, agent: "codex", machine: "laptop", project: "Atlas" } }} />
<Story name="Custom dates" args={{ filters: { ...filters, since: "2026-11-02", until: "2026-11-16" } }} />
<Story name="Home time zone" args={{ timeZone: "America/New_York", filters: { ...filters, since: "2026-10-26", until: "2026-11-01" } }} />
<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
