<script lang="ts">
import ArrowSquareOutIcon from "phosphor-svelte/lib/ArrowSquareOutIcon";
import ArrowsOutSimpleIcon from "phosphor-svelte/lib/ArrowsOutSimpleIcon";
import QuotesIcon from "phosphor-svelte/lib/QuotesIcon";
import XIcon from "phosphor-svelte/lib/XIcon";
import Icon from "$lib/components/Icon.svelte";
import { isAgent } from "../lib/agents";
import {
  evidenceHref,
  type GraphNode,
  nodeHref,
  nodeLine,
  nodeTitle,
} from "../lib/graph";
import { graphIcons } from "../lib/graphIcons";
import { linkGroups, type Shown } from "../lib/graphShown";
import AgentMark from "./AgentMark.svelte";

// The selected node, in words: what it is, its page, and every link drawn
// to it grouped by kind, each naming the node at its other end (a button
// that selects it) and the message the link rests on. This list is the
// graph for a keyboard or a screen reader; the drawing beside it shows the
// same links.
let {
  shown,
  node,
  busy = false,
  onselect,
  onexpand,
  onremove,
}: {
  shown: Shown;
  node: GraphNode;
  busy?: boolean;
  onselect: (id: string) => void;
  /** Expand the node, showing up to `limit` neighbours per kind of link. */
  onexpand: (limit: number) => void;
  onremove: () => void;
} = $props();

const groups = $derived(linkGroups(shown, node.id));
const expanded = $derived(shown.expanded.has(node.id));
const left = $derived(groups.reduce((sum, group) => sum + group.more, 0));
const href = $derived(nodeHref(node, shown));
const relationDetail: Record<string, string> = {
  made: "made",
  edited: "edited",
  read: "read",
  mentioned: "mentioned",
  design: "design choice",
  technology: "technology choice",
  process: "process choice",
};
</script>

<section class="gp" aria-label={`Links of ${nodeTitle(node, 200)}`}>
  <header class="gp-h">
    {#if node.ref.kind === "chat" && node.detail && isAgent(node.detail)}
      <span class="gp-mark"><AgentMark agent={node.detail} /></span>
    {:else}
      <span class="gp-i"><Icon icon={graphIcons[node.ref.kind]} size={18} /></span>
    {/if}
    <div class="gp-t">
      <h2>{nodeTitle(node, 160)}</h2>
      <p class="meta">{nodeLine(node)}</p>
      {#if node.detail && node.ref.kind !== "chat"}<p class="gp-d">{node.detail}</p>{/if}
    </div>
  </header>
  <div class="gp-a">
    {#if !expanded}
      <button class="btn" type="button" disabled={busy} onclick={() => onexpand(12)}><Icon icon={ArrowsOutSimpleIcon} size={15} />{busy ? "Expanding…" : "Expand"}</button>
    {:else if left > 0}
      <button class="btn" type="button" disabled={busy} onclick={() => onexpand(50)}><Icon icon={ArrowsOutSimpleIcon} size={15} />{busy ? "Expanding…" : "Show more links"}</button>
    {/if}
    {#if href && node.ref.kind === "chat"}<a class="gp-open" href={href}>Open chat</a>
    {:else if href}<a class="btn" href={href}><Icon icon={ArrowSquareOutIcon} size={15} />Open</a>{/if}
    <button class="btn" type="button" onclick={onremove}><Icon icon={XIcon} size={15} />Remove</button>
  </div>
  {#if groups.length === 0}
    <p class="meta gp-n">{expanded ? "No links in this selection." : "Expand it to see its links."}</p>
  {/if}
  {#each groups as group (`${group.relation}:${group.outward}`)}
    <div class="gp-g">
      <h3>{group.title}</h3>
      <ul>
        {#each group.links as link (link.edge.id)}
          {@const evidence = evidenceHref(link.edge)}
          <li>
            <button class="gp-l" type="button" onclick={() => onselect(link.other.id)}>
              {#if link.other.ref.kind === "chat" && link.other.detail && isAgent(link.other.detail)}
                <AgentMark agent={link.other.detail} size="sm" />
              {:else}
                <span class="gp-li"><Icon icon={graphIcons[link.other.ref.kind]} size={14} /></span>
              {/if}
              <span class="gp-lt">{nodeTitle(link.other)}</span>
              {#if link.edge.detail && relationDetail[link.edge.detail]}<span class="gp-ld">{relationDetail[link.edge.detail]}</span>{/if}
            </button>
            {#if evidence}<a class="gp-e" href={evidence} aria-label="The message this link rests on" title="The message this link rests on"><Icon icon={QuotesIcon} size={14} /></a>{/if}
          </li>
        {/each}
      </ul>
      {#if group.more > 0}<p class="meta gp-m">{group.more.toLocaleString()} more not shown</p>{/if}
    </div>
  {/each}
</section>

<style>
  .gp {
    display: flex;
    flex-direction: column;
    gap: 14px;
    min-width: 0;
  }
  .gp-h {
    display: flex;
    align-items: flex-start;
    gap: 12px;
  }
  .gp-i {
    display: inline-flex;
    flex: none;
    align-items: center;
    justify-content: center;
    width: 24px;
    height: 24px;
    border-radius: var(--radius-5);
    background: var(--bg-selected);
    color: var(--text-muted);
  }
  .gp-mark :global(.mark) {
    width: 24px;
    height: 24px;
    border-radius: var(--radius-tile-sm);
    box-shadow: none;
  }
  .gp-t {
    min-width: 0;
  }
  .gp-t h2 {
    margin: 0;
    color: var(--text-strong);
    font: var(--type-section);
    overflow-wrap: anywhere;
  }
  .gp-t .meta {
    margin: 3px 0 0;
    font: var(--type-list-sm);
  }
  .gp-d {
    margin: 6px 0 0;
    color: var(--text-muted);
    font: var(--type-list-sm);
    overflow-wrap: anywhere;
  }
  .gp-a {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .gp-open {
    order: -1;
    display: inline-flex;
    min-height: 36px;
    align-items: center;
    padding-inline: 12px;
    background: var(--brand-red);
    border-radius: var(--radius-5);
    color: var(--on-red);
    font: var(--type-list-strong);
  }
  .gp-n,
  .gp-m {
    margin: 0;
    font: var(--type-group);
  }
  .gp-g h3 {
    display: flex;
    align-items: baseline;
    gap: 6px;
    margin: 0 0 6px;
    color: var(--text-faint);
    font: var(--type-group);
  }
  .gp-g ul {
    display: flex;
    flex-direction: column;
    gap: 2px;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .gp-g li {
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .gp-l {
    display: flex;
    flex: 1;
    align-items: center;
    gap: 8px;
    min-width: 0;
    min-height: 36px;
    padding: 0 8px;
    border: 0;
    border-radius: var(--radius-4);
    background: none;
    color: var(--text-body);
    font: var(--type-list);
    text-align: left;
    cursor: pointer;
  }
  .gp-l:hover {
    background: var(--surface-hover);
  }
  .gp-l:focus-visible,
  .gp-e:focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: 1px;
  }
  .gp-li {
    display: inline-flex;
    flex: none;
  }
  .gp-lt {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .gp-ld {
    flex: none;
    color: var(--text-faint);
    font: var(--type-group);
  }
  .gp-e {
    display: inline-flex;
    flex: none;
    padding: 5px;
    border-radius: var(--radius-4);
    color: var(--text-faint);
  }
  .gp-e:hover {
    background: var(--surface-hover);
    color: var(--text-body);
  }
</style>
