<script lang="ts">
// The month's sections as one row of chips under its heading, so a long
// month, nine screens on a phone, can be crossed in one tap. Choosing one
// scrolls its section to the top; the page and its text do not change. On a
// narrow screen the row scrolls sideways rather than wrapping, so it stays
// one line high whatever the month holds.
let { sections }: { sections: readonly { readonly id: string; readonly label: string }[] } =
  $props();

function go(id: string): void {
  document.getElementById(id)?.closest("section")?.scrollIntoView({ block: "start" });
}
</script>

<nav class="index" aria-label="Sections of your month">
  {#each sections as section (section.id)}
    <button type="button" class="chip" onclick={() => go(section.id)}>{section.label}</button>
  {/each}
</nav>

<style>
  .index { display: flex; gap: 6px; min-width: 0; overflow-x: auto; scrollbar-width: none; overscroll-behavior-x: contain; }
  .index::-webkit-scrollbar { display: none; }
  .chip { flex: none; min-height: 32px; font-size: 12.5px; cursor: pointer; }
</style>
