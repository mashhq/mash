<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import type { TouchingChat } from "../lib/references";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { chat, touchingChats } from "../stories/fixtures";
import ReferenceChats from "./ReferenceChats.svelte";

// The chats that touched one reference, on its page, from the demo's
// made-up chats: each row opens at the message that shows how.
const opened = touchingChats("pull_request", `github.com/harbor-goods/storefront#${214}`);
const edited = touchingChats("file", "src/auth/session.ts");
const store = "github.com/harbor-goods/storefront";
const mobile = "github.com/harbor-goods/mobile-app";
// One path in two repositories, as a file's page lists it before it is narrowed.
const spread: TouchingChat[] = [
  {
    chat: chat("release-0-2"),
    references: [
      {
        kind: "file",
        key: "package.json",
        repository: store,
        relations: ["edited"],
        evidence: [{ relation: "edited", messageId: "release-0-2-14" }],
      },
    ],
  },
  {
    chat: chat("offline-cart"),
    references: [
      {
        kind: "file",
        key: "package.json",
        repository: mobile,
        relations: ["read", "mentioned"],
        evidence: [
          { relation: "read", messageId: "offline-cart-1" },
          { relation: "mentioned", messageId: "offline-cart-2" },
        ],
      },
    ],
  },
];
const { Story } = defineMeta({
  title: "Blocks/ReferenceChats",
  component: ReferenceChats,
  args: { chats: opened },
});
</script>

<Story name="Default" />

<Story name="States" asChild>
  <Cases width={720}>
    <Case label="a pull request" note="the chat that opened it and then mentioned it">
      <ReferenceChats chats={opened} />
    </Case>
    <Case label="a file" note="the chat that edited it">
      <ReferenceChats chats={edited} />
    </Case>
    <Case label="a path in two repositories" note="each row names its repository">
      <ReferenceChats chats={spread} />
    </Case>
  </Cases>
</Story>

<Story name="On a phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} asChild>
  <ReferenceChats chats={spread} />
</Story>
