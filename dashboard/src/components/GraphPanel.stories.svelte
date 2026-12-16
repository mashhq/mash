<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { type GraphNode, type NodeRef, nodeId } from "../lib/graph";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { graphFixture } from "../stories/graphFixtures";
import GraphPanel from "./GraphPanel.svelte";

// The graph explorer's side panel, over the demo's made-up history: the
// selected node in words and its links grouped by kind, each with the
// message it rests on.
const chat: NodeRef = { kind: "chat", scope: "laptop", key: "sign-in-tokens" };
const subject: NodeRef = { kind: "subject", scope: "", key: "s-postgres" };
const expanded = graphFixture(chat);
const subjectShown = graphFixture(subject);
const node = (shown: typeof expanded, ref: NodeRef) => shown.nodes.get(nodeId(ref)) as GraphNode;
const project = [...expanded.nodes.values()].find(
  (item) => item.ref.kind === "project",
) as GraphNode;
const ignore = () => {};
const { Story } = defineMeta({
  title: "Blocks/GraphPanel",
  component: GraphPanel,
  args: {
    shown: expanded,
    node: node(expanded, chat),
    onselect: ignore,
    onexpand: ignore,
    onremove: ignore,
  },
});
</script>

<Story name="Default" asChild>
  <div class="column"><GraphPanel shown={expanded} node={node(expanded, chat)} onselect={ignore} onexpand={ignore} onremove={ignore} /></div>
</Story>

<Story name="States" asChild>
  <Cases>
    <Case label="expanded" note="a chat's project, topics, choices, files and the memory citing it">
      <div class="column"><GraphPanel shown={expanded} node={node(expanded, chat)} onselect={ignore} onexpand={ignore} onremove={ignore} /></div>
    </Case>
    <Case label="not expanded" note="a neighbour drawn but not yet expanded offers Expand">
      <div class="column"><GraphPanel shown={expanded} node={project} onselect={ignore} onexpand={ignore} onremove={ignore} /></div>
    </Case>
    <Case label="expanding" note="while its links are read">
      <div class="column"><GraphPanel shown={expanded} node={project} busy onselect={ignore} onexpand={ignore} onremove={ignore} /></div>
    </Case>
    <Case label="a subject" note="the chats whose choices name it, with the kind of each choice">
      <div class="column"><GraphPanel shown={subjectShown} node={node(subjectShown, subject)} onselect={ignore} onexpand={ignore} onremove={ignore} /></div>
    </Case>
  </Cases>
</Story>

<style>
  .column {
    width: 320px;
  }
</style>
