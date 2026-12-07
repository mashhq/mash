<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { childrenOf } from "../lib/subagents";
import { buildTrace } from "../lib/trace";
import { catalog, chat, traceOf } from "../stories/fixtures";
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
    turn.calls.map(({ startMs: _, durationMs: __, ...call }) => ({
      ...call,
      ordinal: call.ordinal + 1,
    })),
  ),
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
<Story name="Branch" args={{ trace: traceOf("sign-in-tokens"), subagents: [] }} />
<Story name="Unknown durations" args={{ trace: traceOf("staging-database-costs"), subagents: [] }} />
<Story name="No timestamps" args={{ trace: undated }} />
<Story name="Subagents with no recorded starting call" args={{ trace: traceOf("docs-hierarchy"), subagents: childrenOf(catalog.all, chat("docs-hierarchy")) }} />
<Story name="Short chat" args={{ trace: traceOf("spanish-sign-in"), subagents: [] }} />
<Story name="Longer than one read" args={{ truncated: true }} />
<Story name="Empty" args={{ trace: buildTrace([], []), subagents: [] }} />
<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
