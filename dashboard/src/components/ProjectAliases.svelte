<script lang="ts">
import type { Identifier, KnownGroup } from "../lib/projects";

// "Also known as": every address and folder a project's chats and memories
// are found under, with how each was attached. Rows the alias table holds
// can be detached; a folder its chats ran in belongs through them and has
// nothing to detach.
let {
  name,
  groups,
  detach,
}: {
  name: string;
  groups: readonly KnownGroup[];
  /** Offered when this dashboard takes changes. */
  detach?: (identifier: Identifier) => void;
} = $props();
</script>

<div class="card ak">
  <p class="ak-n">A chat or memory belongs to {name} when it carries any of these. Detaching never deletes history.</p>
  {#each groups as group (group.title)}
    <h3 class="ak-h">{group.title}</h3>
    <ul>
      {#each group.rows as row (row.label)}
        <li>
          <span class="ak-t"><code>{row.label}</code><span>{row.detail} · {row.how === "added" ? "Added by you" : "Found automatically"}</span></span>
          {#if row.alias && detach}{@const alias = row.alias}<button class="a ak-d" type="button" aria-label="Detach {row.label}" onclick={() => detach(alias)}>Detach</button>{/if}
        </li>
      {/each}
    </ul>
  {/each}
</div>

<style>
  .ak {
    padding: 16px 18px;
  }
  .ak-n {
    margin: 0 0 6px;
    color: var(--text-muted);
    font-size: 13px;
  }
  .ak-h {
    margin: 16px 0 4px;
    color: var(--text-faint);
    font-size: 11.5px;
    font-weight: var(--weight-label);
    letter-spacing: 0.04em;
    text-transform: uppercase;
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 10px 0;
    border-top: var(--border-divider);
  }
  .ak-t {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
  }
  .ak-t code {
    overflow-wrap: anywhere;
    color: var(--text-strong);
    font-size: 13px;
  }
  .ak-t span {
    color: var(--text-muted);
    font-size: 12px;
  }
  .ak-d {
    flex: none;
    font-size: 13px;
  }
</style>
