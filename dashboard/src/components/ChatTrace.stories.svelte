<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { childrenOf } from "../lib/subagents";
import { buildTrace } from "../lib/trace";
import type { CallRow } from "../lib/traceQueries";
import { catalog, chat, traceOf, traceRows } from "../stories/fixtures";
import ChatTrace from "./ChatTrace.svelte";

// One story per state of a trace, each from a chat in the demo's history.
const release = traceOf("release-0-2");
const subagents = childrenOf(catalog.all, chat("release-0-2"));
// A chat whose agent recorded no times at all: nothing is drawn or added up.
const undated = buildTrace(
  release.turns.flatMap((turn) =>
    turn.messageId === undefined
      ? []
      : [
          {
            id: turn.id,
            boundary: turn.boundary,
            messageId: turn.messageId,
            ordinal: turn.number,
            role: turn.role,
            preview: turn.preview,
          },
        ],
  ),
  release.turns.flatMap((turn) =>
    turn.calls.map(({ startMs: _, durationMs: __, estimatedMs: ___, ...call }) => ({
      ...call,
      ordinal: call.ordinal + 1,
    })),
  ),
);

// The release chat with its runtimes retold: the demo has it with measured,
// estimated and unknown calls together, and each story below shows one more
// way the same calls can be timed.
const rows = traceRows("release-0-2");
const retold = (tell: (call: CallRow, length: number) => Partial<CallRow>) =>
  buildTrace(
    rows.turns,
    rows.calls.map((row) => {
      const { durationMs, estimatedMs, ...call } = row;
      const length = durationMs ?? estimatedMs;
      return length === undefined ? row : { ...call, ...tell(row, length) };
    }),
  );
// An agent that records no runtimes: every time is an estimate, and the two
// subagents, started from one message, share a start and overlap.
const shared = rows.calls.find((call) => call.name === "Agent")?.startMs;
const estimated = retold((call, length) => ({
  estimatedMs: length,
  ...(call.name === "Agent" && shared !== undefined ? { startMs: shared } : {}),
}));
// An agent that times every tool it runs.
const measured = retold((_, length) => ({ durationMs: length }));
// A loop whose calls are timed differently: its total keeps them apart.
const loop = rows.calls.filter((call) => call.name === "Bash")[1]?.id;
const mixedLoop = retold((call, length) =>
  call.id === loop || call.durationMs === undefined
    ? { estimatedMs: length }
    : { durationMs: length },
);

const { Story } = defineMeta({
  title: "Blocks/ChatTrace",
  component: ChatTrace,
  args: {
    trace: release,
    subagents,
    messageHref: (message: string) => `#/chat/demo?message=${message}`,
  },
});
</script>
<Story name="Tool loop and subagent hand-offs" />
<Story name="Estimated durations" args={{ trace: estimated }} />
<Story name="Measured durations" args={{ trace: measured }} />
<Story name="Loop of measured and estimated calls" args={{ trace: mixedLoop }} />
<Story name="Branch" args={{ trace: traceOf("sign-in-tokens"), subagents: [] }} />
<Story name="Unknown durations" args={{ trace: traceOf("staging-database-costs"), subagents: [] }} />
<Story name="No timestamps" args={{ trace: undated }} />
<Story name="Subagents with no recorded starting call" args={{ trace: traceOf("docs-hierarchy"), subagents: childrenOf(catalog.all, chat("docs-hierarchy")) }} />
<Story name="Short chat" args={{ trace: traceOf("spanish-sign-in"), subagents: [] }} />
<Story name="Longer than one read" args={{ truncated: true }} />
<Story name="Empty" args={{ trace: buildTrace([], []), subagents: [] }} />
<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
