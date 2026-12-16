<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { type NodeRef, nodeId, nodeKinds } from "../lib/graph";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { graphFixture } from "../stories/graphFixtures";
import GraphCanvas from "./GraphCanvas.svelte";

// The graph explorer's drawing, over the demo's made-up history. The same
// steps always draw the same picture: new nodes are placed by their
// identity and laid out for a fixed number of steps.
const chat: NodeRef = { kind: "chat", scope: "laptop", key: "sign-in-tokens" };
const project: NodeRef = { kind: "project", scope: "", key: "github.com/harbor-goods/storefront" };
const one = graphFixture(chat);
const grown = graphFixture(chat, [project]);
const chapters = graphFixture(chat, [], nodeKinds);
const ignore = () => {};
const { Story } = defineMeta({
  title: "Blocks/GraphCanvas",
  component: GraphCanvas,
  args: { shown: one, selected: nodeId(chat), onselect: ignore },
});
</script>

<Story name="Default" asChild>
  <div class="frame"><GraphCanvas shown={one} selected={nodeId(chat)} onselect={ignore} /></div>
</Story>

<Story name="States" asChild>
  <Cases>
    <Case label="one hop" note="a chat and its neighbours, the chat selected">
      <div class="frame"><GraphCanvas shown={one} selected={nodeId(chat)} onselect={ignore} /></div>
    </Case>
    <Case label="nothing selected" note="every node at full strength, labels thinned to fit">
      <div class="frame"><GraphCanvas shown={grown} onselect={ignore} /></div>
    </Case>
    <Case label="two hops" note="its project expanded too, the project selected: the rest dims">
      <div class="frame"><GraphCanvas shown={grown} selected={nodeId(project)} onselect={ignore} /></div>
    </Case>
    <Case label="with chapters" note="chapters shown when the reader asks for every kind">
      <div class="frame"><GraphCanvas shown={chapters} selected={nodeId(chat)} onselect={ignore} /></div>
    </Case>
  </Cases>
</Story>

<style>
  .frame {
    width: 560px;
    height: 360px;
  }
</style>
