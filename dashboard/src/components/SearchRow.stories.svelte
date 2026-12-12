<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { chat, recordOf, subagentChat } from "../stories/fixtures";
import SearchRow from "./SearchRow.svelte";

const found = chat("sign-in-tokens");
const passage =
  "Move sign-in to short-lived tokens: fifteen-minute access tokens with a refresh token the server holds, so signing out reaches every device.";

// Made-up chapters: one known by where it starts, one Mashy named.
const placed = { number: 3, count: 8, startedMs: Date.UTC(2026, 11, 9, 13, 20) };
const named = { ...placed, title: "Moving the mobile app onto the new tokens" };

const { Story } = defineMeta({
  title: "Blocks/SearchRow",
  component: SearchRow,
  args: { chat: found, href: "#/chat/sign-in-tokens", query: "tokens", snippet: passage },
});
</script>

<Story name="Default" />

<Story name="States" asChild>
  <Cases width={640}>
    <Case label="found by its words"><SearchRow chat={found} href="#/chat/sign-in-tokens" query="tokens" snippet={passage} /></Case>
    <Case label="current" note="the row the preview shows"><SearchRow chat={found} href="#/chat/sign-in-tokens" query="tokens" snippet={passage} selected /></Case>
    <Case label="with decisions"><SearchRow chat={found} href="#/chat/sign-in-tokens" query="tokens" snippet={passage} decisions={2} /></Case>
    <Case label="saved as a memory" note="each chip opens its memory"><SearchRow chat={found} href="#/chat/sign-in-tokens" query="tokens" snippet={passage} saved={[recordOf("decision")]} /></Case>
    <Case label="saved as several" note="two are named"><SearchRow chat={found} href="#/chat/sign-in-tokens" query="tokens" snippet={passage} saved={[recordOf("decision"), recordOf("preference"), recordOf("decision")]} /></Case>
    <Case label="a subagent"><SearchRow chat={subagentChat} href="#/chat/{subagentChat.id}" query="release" snippet="Checked the release notes against the merged pull requests." parentTitle="Ship the 0.2.0 release" /></Case>
    <Case label="in a chapter" note="its chapters were read recently"><SearchRow chat={found} href="#/chat/sign-in-tokens" query="tokens" snippet={passage} chapter={placed} timeZone="Europe/Berlin" /></Case>
    <Case label="in a named chapter" note="Mashy wrote its name on Summarize"><SearchRow chat={found} href="#/chat/sign-in-tokens" query="tokens" snippet={passage} chapter={named} timeZone="Europe/Berlin" /></Case>
    <Case label="no passage" note="listed, not searched"><SearchRow chat={found} href="#/chat/sign-in-tokens" /></Case>
  </Cases>
</Story>

<Story name="On a phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} args={{ decisions: 1 }} />
