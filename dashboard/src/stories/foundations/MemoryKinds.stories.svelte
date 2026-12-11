<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import KindIcon from "../../components/KindIcon.svelte";
import KindPill from "../../components/KindPill.svelte";
import TopicTile from "../../components/TopicTile.svelte";
import { kinds } from "../../lib/records";
import { kindFallback, kindTint } from "../../lib/topicIcons";

// A memory's kind keeps one tint wherever it is shown: butter for a decision,
// blue for a preference, teal for a note, on the pill and the icon, always
// beside the kind's own glyph. A memory's topic tile takes the kind's tint
// too, with a note neutral, so the two kinds that are choices stand out; a
// memory with no topic icon draws its kind's stand-in there.
const { Story } = defineMeta({ title: "Foundations/Memory kinds" });
</script>

<Story name="Tints" asChild>
  <table>
    <thead>
      <tr><th>kind</th><th>topic tile</th><th>without a topic</th><th>pill</th><th>icon</th><th>roles</th></tr>
    </thead>
    <tbody>
      {#each kinds as kind (kind)}
        <tr>
          <th>{kind}</th>
          <td><TopicTile icon="rocket" fallback={kindFallback[kind] ?? "pencil-simple"} tint={kindTint(kind)} /></td>
          <td><TopicTile icon={null} fallback={kindFallback[kind] ?? "pencil-simple"} tint={kindTint(kind)} /></td>
          <td><KindPill {kind} /></td>
          <td><KindIcon {kind} size={16} /></td>
          <td><code>--kind-{kind}-bg</code> <code>--kind-{kind}-text</code> <code>--icon-tint-{kind}</code></td>
        </tr>
      {/each}
    </tbody>
  </table>
</Story>

<style>
  table {
    border-collapse: collapse;
  }
  th,
  td {
    padding: 10px 26px 10px 0;
    text-align: left;
    vertical-align: middle;
  }
  th,
  code {
    font-family: var(--type-mono);
    font-size: 11.5px;
    font-weight: var(--weight-regular);
    color: var(--text-faint);
  }
</style>
