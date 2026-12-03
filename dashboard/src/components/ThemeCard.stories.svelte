<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import ThemeCard from "./ThemeCard.svelte";

const { Story } = defineMeta({
  title: "Blocks/ThemeCard",
  component: ThemeCard,
  args: { kind: "topics", onclick: () => {} },
});
</script>
<Story name="Themes" />
<Story name="Categories" args={{ categories: true }} />
<Story name="Related chats" args={{ kind: "clusters" }} />
<Story name="Related turns" args={{ kind: "clusters", unit: "turn" }} />
<Story name="Loading" args={{ disabled: true }} />
