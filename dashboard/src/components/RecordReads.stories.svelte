<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import type { RecordReads as Reads } from "../lib/recordReads";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import RecordReads from "./RecordReads.svelte";

// A memory's read signal as its page shows it, with made-up counts.
const since = Date.parse("2026-12-11T08:00:00Z");
const asked: Reads = {
  asked: 14,
  injected: 30,
  lastAskedAt: Date.parse("2026-12-19T10:00:00Z"),
  agents: ["claude-code", "codex"],
  recording: true,
  since,
};
const never: Reads = { ...asked, asked: 0, injected: 0, lastAskedAt: null, agents: [] };
const { Story } = defineMeta({
  title: "Blocks/RecordReads",
  component: RecordReads,
  args: { reads: asked },
});
</script>

<Story name="Default" />

<Story name="States" asChild>
  <Cases width={560}>
    <Case label="asked for, with the agents that asked"><RecordReads reads={asked} /></Case>
    <Case label="asked once, by a program that named no agent"><RecordReads reads={{ ...asked, asked: 1, injected: 0, agents: [] }} /></Case>
    <Case label="never asked for since the log began"><RecordReads reads={never} /></Case>
    <Case label="only shown by the plugin, never asked for"><RecordReads reads={{ ...never, injected: 6 }} /></Case>
    <Case label="the log is on and holds nothing yet"><RecordReads reads={{ ...never, since: null }} /></Case>
    <Case label="the usage log is off"><RecordReads reads={{ ...never, recording: false, since: null }} /></Case>
    <Case label="the log was turned off after it counted"><RecordReads reads={{ ...asked, recording: false }} /></Case>
  </Cases>
</Story>
