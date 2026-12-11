<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { type TileTint, topicIconNames, topicIcons } from "../lib/topicIcons";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import TopicTile from "./TopicTile.svelte";

// The fixed list of topic icons and every tint a tile takes.
const { Story } = defineMeta({
  title: "Blocks/TopicTile",
  component: TopicTile,
  args: { icon: "rocket", fallback: "dots-three-circle", tint: "decision" },
});
const groups = [...new Set(topicIconNames.map((name) => topicIcons[name].group))];
const tints: readonly { tint: TileTint; says: string }[] = [
  { tint: "decision", says: "a decision" },
  { tint: "preference", says: "a preference" },
  { tint: "note", says: "a note" },
  { tint: "neutral", says: "friction, a question, the time pattern" },
  { tint: "fix", says: "a fix" },
  ...([1, 2, 3, 4, 5, 6, 7, 8] as const).map((tint) => ({
    tint,
    says: "a topic, area or project",
  })),
];
</script>

<Story name="Default" />

<Story name="Every glyph" asChild>
  <div class="groups">
    {#each groups as group (group)}
      <section>
        <h3>{group}</h3>
        <div class="glyphs">
          {#each topicIconNames.filter((name) => topicIcons[name].group === group) as name (name)}
            <div class="glyph"><TopicTile icon={name} fallback="dots-three-circle" /><span><b>{topicIcons[name].label}</b><code>{name}</code></span></div>
          {/each}
        </div>
      </section>
    {/each}
  </div>
</Story>

<Story name="Tints" asChild>
  <Cases row>
    {#each tints as { tint, says } (tint)}
      <Case label={String(tint)} note={says}><TopicTile icon="rocket" fallback="dots-three-circle" {tint} /></Case>
    {/each}
  </Cases>
</Story>

<Story name="Sizes and states" asChild>
  <Cases row>
    <Case label="full" note="42px, 38px on a phone"><TopicTile icon="key" fallback="handshake" tint="decision" /></Case>
    <Case label="compact" note="34px, dense lists"><TopicTile icon="key" fallback="handshake" tint="decision" compact /></Case>
    <Case label="no icon" note="the kind's own glyph"><TopicTile icon={null} fallback="sliders-horizontal" tint="preference" /></Case>
    <Case label="unknown name" note="from a newer Mash"><TopicTile icon="sparkle" fallback="pencil-simple" tint="note" /></Case>
    <Case label="dim" note="replaced or withdrawn"><TopicTile icon="rocket" fallback="handshake" tint="decision" dim /></Case>
  </Cases>
</Story>

<style>
  .groups {
    display: grid;
    gap: 22px;
  }
  h3 {
    margin: 0 0 10px;
    font-size: 12px;
    font-weight: var(--weight-label);
    color: var(--text-muted);
  }
  .glyphs {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(190px, 1fr));
    gap: 12px 18px;
  }
  .glyph {
    display: flex;
    align-items: center;
    gap: 12px;
    min-width: 0;
  }
  .glyph span {
    display: grid;
    gap: 2px;
    min-width: 0;
  }
  b {
    font-size: 13px;
    font-weight: var(--weight-label);
    color: var(--text-strong);
  }
  code {
    font-family: var(--type-mono);
    font-size: 11.5px;
    color: var(--text-faint);
  }
</style>
