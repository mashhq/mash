<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { type Reference, touched } from "../lib/references";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { chatReferences } from "../stories/fixtures";
import ChatReferences from "./ChatReferences.svelte";

// Beside a chat: the pull requests, issues, commits and files it touched,
// from the demo's made-up chats. One quiet line that opens to the list;
// with none, nothing is shown at all.
const flaky = touched(chatReferences("flaky-checkout-test"));
const signIn = touched(chatReferences("sign-in-tokens"));
const store = "github.com/harbor-goods/storefront";
const many: Reference[] = [
  {
    kind: "issue",
    key: `${store}#${198}`,
    relation: "mentioned",
    messageId: "m1",
    repository: store,
  },
  ...["8c41d07", "51e0b3a", "f02c9d4"].map(
    (key): Reference => ({
      kind: "commit",
      key,
      relation: "made",
      messageId: "m2",
      repository: store,
    }),
  ),
  ...Array.from(
    { length: 14 },
    (_, index): Reference => ({
      kind: "file",
      key: `src/checkout/step-${index + 1}.ts`,
      relation: "edited",
      messageId: `m${index + 3}`,
      repository: store,
    }),
  ),
  { kind: "file", key: "README.md", relation: "read", messageId: "m20", repository: store },
];
const messageHref = (message: string) =>
  `#/chat/flaky-checkout-test?node=workstation&message=${message}`;
const { Story } = defineMeta({
  title: "Blocks/ChatReferences",
  component: ChatReferences,
  args: { items: flaky, messageHref },
});
</script>

<Story name="Default" />

<Story name="States" asChild>
  <Cases>
    <Case label="none" note="nothing named: the section is not shown">
      <div class="column"><ChatReferences items={[]} {messageHref} /></div>
    </Case>
    <Case label="one file" note="the sign-in chat edited one file">
      <div class="column"><ChatReferences items={signIn} {messageHref} /></div>
    </Case>
    <Case label="opened" note="a pull request it opened, a commit it made and a file it edited, opened">
      <div class="column"><ChatReferences open items={flaky} {messageHref} /></div>
    </Case>
    <Case label="many" note="three commits, fourteen edited files and an issue it mentioned, opened">
      <div class="column"><ChatReferences open items={touched(many)} {messageHref} /></div>
    </Case>
    <Case label="more than the service sends" note="it says the list is the chat's first">
      <div class="column"><ChatReferences open items={touched(many)} truncated {messageHref} /></div>
    </Case>
  </Cases>
</Story>

<style>
  .column {
    width: 260px;
  }
</style>
