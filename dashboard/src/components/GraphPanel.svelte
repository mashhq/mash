<script lang="ts">
import ArrowSquareOutIcon from "phosphor-svelte/lib/ArrowSquareOutIcon";
import ArrowsOutSimpleIcon from "phosphor-svelte/lib/ArrowsOutSimpleIcon";
import QuotesIcon from "phosphor-svelte/lib/QuotesIcon";
import XIcon from "phosphor-svelte/lib/XIcon";
import Icon from "$lib/components/Icon.svelte";
import {
  evidenceHref,
  type GraphNode,
  kindRole,
  nodeHref,
  nodeLine,
  nodeTitle,
} from "../lib/graph";
import { graphIcons } from "../lib/graphIcons";
import { linkGroups, type Shown } from "../lib/graphShown";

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
const tint = (item: GraphNode) => `var(${kindRole[item.ref.kind]})`;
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
    <span class="gp-i" style:color={tint(node)}><Icon icon={graphIcons[node.ref.kind]} size={18} /></span>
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
    {#if href}<a class="btn" href={href}><Icon icon={ArrowSquareOutIcon} size={15} />Open</a>{/if}
    <button class="btn" type="button" onclick={onremove}><Icon icon={XIcon} size={15} />Remove</button>
  </div>
  {#if groups.length === 0}
    <p class="meta gp-n">{expanded ? "Mash stores no links for it in this selection." : "Expand it to see its links."}</p>
  {/if}
  {#each groups as group (`${group.relation}:${group.outward}`)}
    <div class="gp-g">
      <h3>{group.title}<span class="gp-c">{(group.links.length + group.more).toLocaleString()}</span></h3>
      <ul>
        {#each group.links as link (link.edge.id)}
          {@const evidence = evidenceHref(link.edge)}
          <li>
            <button class="gp-l" type="button" onclick={() => onselect(link.other.id)}>
              <span class="gp-li" style:color={tint(link.other)}><Icon icon={graphIcons[link.other.ref.kind]} size={14} /></span>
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
    width: 34px;
    height: 34px;
    border-radius: var(--radius-7);
    background: var(--surface-raised);
  }
  .gp-t {
    min-width: 0;
  }
  .gp-t h2 {
    margin: 0;
    color: var(--text-strong);
    font-size: 15px;
    font-weight: var(--weight-label);
    line-height: 1.35;
    overflow-wrap: anywhere;
  }
  .gp-t .meta {
    margin: 3px 0 0;
    font-size: 12.5px;
  }
  .gp-d {
    margin: 6px 0 0;
    color: var(--text-muted);
    font-size: 12.5px;
    line-height: 1.5;
    overflow-wrap: anywhere;
  }
  .gp-a {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .gp-n,
  .gp-m {
    margin: 0;
    font-size: 12.5px;
  }
  .gp-g h3 {
    display: flex;
    align-items: baseline;
    gap: 6px;
    margin: 0 0 6px;
    color: var(--text-muted);
    font-size: 12px;
    font-weight: var(--weight-label);
  }
  .gp-c {
    color: var(--text-faint);
    font-variant-numeric: tabular-nums;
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
    padding: 5px 6px;
    border: 0;
    border-radius: var(--radius-4);
    background: none;
    color: var(--text-body);
    font: inherit;
    font-size: 13px;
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
    font-size: 12px;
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
