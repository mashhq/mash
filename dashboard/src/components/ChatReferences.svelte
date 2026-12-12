<script lang="ts">
// Beside a chat: the pull requests, issues, commits and files it made,
// edited, read or mentioned, as the service found them in its dialogue and
// tool calls. Closed it is one quiet line ("Opened #340 · 3 commits · edited
// 14 files"); open it lists each by kind, its name leading to every chat
// that touched it and each way this chat did leading to the message that
// shows it, opened and marked in the transcript. With none it shows nothing at all.
import CaretRightIcon from "phosphor-svelte/lib/CaretRightIcon";
import LinkSimpleIcon from "phosphor-svelte/lib/LinkSimpleIcon";
import Icon from "$lib/components/Icon.svelte";
import { referenceIcons } from "../lib/referenceIcons";
import {
  kindLabels,
  kinds,
  relationWord,
  repositoryName,
  shortName,
  summaryLine,
  type Touched,
} from "../lib/references";
import { referenceHref } from "../lib/route.svelte";

let {
  items,
  truncated = false,
  open = false,
  messageHref,
}: {
  /** Each identifier the chat touched, in the order it first did. */
  items: readonly Touched[];
  /** The service sent only the chat's first references. */
  truncated?: boolean;
  /** Whether the list starts open; the reader opens it otherwise. */
  open?: boolean;
  /** Where the message that is a reference's evidence is shown, opened and marked. */
  messageHref: (message: string) => string;
} = $props();
const groups = $derived(
  kinds.flatMap((kind) => {
    const found = items.filter((item) => item.kind === kind);
    return found.length ? [{ kind, found }] : [];
  }),
);
/** Where a file sits in its repository, without its name. */
const folder = (key: string): string => key.split("/").slice(0, -1).join("/");
</script>

{#if items.length}
<div class="refs">
  <h2 class="cs-h"><span><Icon icon={LinkSimpleIcon} size={14} />In this chat</span></h2>
  <details class="fold lite" {open}>
    <summary><Icon icon={CaretRightIcon} class="cv" size={14} /><span class="line">{summaryLine(items)}</span></summary>
    <div class="body">
      {#each groups as group (group.kind)}
        <h3>{kindLabels[group.kind]}<small>{group.found.length.toLocaleString()}</small></h3>
        <ul>
          {#each group.found as item (item.repository + item.key)}
            <li>
              <a class="name" href={referenceHref(item.kind, item.key, item.kind === "file" ? item.repository : "")} title={item.kind === "commit" ? item.key : `${item.kind === "file" ? item.key : shortName(item.kind, item.key)} in ${repositoryName(item.repository)}`}>
                <Icon icon={referenceIcons[item.kind]} size={13} />
                <b class:mono={item.kind === "commit"}>{shortName(item.kind, item.key)}</b>
                {#if item.kind === "file" && folder(item.key)}<small>{folder(item.key)}</small>{/if}
              </a>
              <span class="how">
                {#each item.evidence as entry (entry.relation)}
                  <a href={messageHref(entry.messageId)} title="Show the message">{relationWord(item.kind, entry.relation)}</a>
                {/each}
              </span>
            </li>
          {/each}
        </ul>
      {/each}
      {#if truncated}<p class="note">Only this chat’s first references are listed.</p>{/if}
    </div>
  </details>
</div>
{/if}

<style>
  .refs {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .cs-h {
    display: flex;
    align-items: center;
    min-height: 32px;
    margin-top: 14px;
    padding: 6px 8px 4px;
    font-size: 12px;
    font-weight: var(--weight-label);
    color: var(--text-faint);
  }
  .cs-h > span {
    display: inline-flex;
    align-items: center;
    gap: 7px;
  }
  details {
    padding: 0 8px;
  }
  summary {
    font-size: 12.5px;
    line-height: 1.45;
    color: var(--text-muted);
  }
  .line {
    min-width: 0;
  }
  .body {
    display: flex;
    flex-direction: column;
    gap: 4px;
    max-height: 44vh;
    margin-top: 6px;
    overflow-y: auto;
    scrollbar-width: thin;
    scrollbar-color: var(--line-outline) transparent;
  }
  h3 {
    display: flex;
    align-items: baseline;
    gap: 6px;
    margin: 6px 0 0;
    font-size: 11.5px;
    font-weight: var(--weight-label);
    color: var(--text-faint);
  }
  ul {
    display: flex;
    flex-direction: column;
    gap: 1px;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }
  .name {
    display: inline-flex;
    flex: 1;
    align-items: center;
    gap: 6px;
    min-width: 0;
    padding: 4px 6px;
    border-radius: var(--radius-6);
    color: var(--text-strong);
  }
  .name:hover {
    background: var(--surface-hover);
    color: var(--text-strong);
  }
  .name :global(svg) {
    flex: none;
    color: var(--text-faint);
  }
  b {
    flex: none;
    font-size: 12.5px;
    font-weight: var(--weight-regular);
  }
  .mono {
    font-family: var(--type-mono);
    font-size: 12px;
  }
  .name small {
    overflow: hidden;
    font-size: 11.5px;
    color: var(--text-faint);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .how {
    display: inline-flex;
    flex: none;
    gap: 2px;
  }
  .how a {
    padding: 2px 5px;
    border-radius: var(--radius-6);
    font-size: 11.5px;
    color: var(--text-faint);
  }
  .how a:hover {
    background: var(--surface-hover);
    color: var(--text-strong);
  }
  .note {
    margin: 4px 0 0;
    font-size: 11.5px;
    color: var(--text-faint);
  }
</style>
