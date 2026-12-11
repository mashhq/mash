<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { insightFixture } from "../demo/insights";
import { contextChats, hourChats, hourChatsQuery } from "../lib/reflectionChats";
import { reflectionCurrent, reflectionPeriod } from "../stories/reflectionFixtures";
import ReflectionChats from "./ReflectionChats.svelte";

// The chats behind a mark on "Your month": a topic's, an hour's, while they
// are read, when they could not be, and when there are none.
const context = reflectionCurrent.context;
const topic = reflectionCurrent.writeup?.topics[0];
const topicSheet = {
  title: topic?.name ?? "",
  lede: "The chats Mashy put in this topic this month, the busiest first.",
  chats: contextChats(context, topic?.chats ?? []),
};
const query = hourChatsQuery(reflectionPeriod, null, 2, 16);
const hourSheet = {
  title: "Tuesday 4 PM",
  lede: "Chats with the 12 prompts you typed at this hour this month (UTC time), the most first.",
  chats: hourChats(insightFixture(query.sql, query.parameters, Date.UTC(2026, 11, 9, 12))),
};
const { Story } = defineMeta({
  title: "Blocks/ReflectionChats",
  component: ReflectionChats,
  args: { sheet: topicSheet, open: true },
});
</script>

<Story name="A topic's chats" tags={["screen"]} />
<Story name="An hour's chats" tags={["screen"]} args={{ sheet: hourSheet }} />
<Story name="Finding the chats" tags={["screen"]} args={{ sheet: { ...hourSheet, chats: null } }} />
<Story name="Could not read" tags={["screen"]} args={{ sheet: { ...hourSheet, chats: null }, error: "Mash Insights is not running." }} />
<Story name="No chats" tags={["screen"]} args={{ sheet: { ...topicSheet, chats: [] } }} />
<Story name="Phone" tags={["phone", "screen"]} globals={{ viewport: { value: "phone" } }} />
