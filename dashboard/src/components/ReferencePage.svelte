<script lang="ts">
import { createInfiniteQuery } from "@tanstack/svelte-query";
import ArrowSquareOutIcon from "phosphor-svelte/lib/ArrowSquareOutIcon";
import CaretDownIcon from "phosphor-svelte/lib/CaretDownIcon";
import Icon from "$lib/components/Icon.svelte";
import { graphHref } from "../lib/graph";
import { stableRead } from "../lib/queries";
import { referenceIcons } from "../lib/referenceIcons";
import {
  type ReferenceKind,
  referencePage,
  referenceTitle,
  repositoryName,
  type TouchingChat,
} from "../lib/references";
import { referenceHref } from "../lib/route.svelte";
import EmptyState from "./EmptyState.svelte";
import QueryError from "./QueryError.svelte";
import ReferenceChats from "./ReferenceChats.svelte";
import Skeleton from "./Skeleton.svelte";

// One pull request, issue, commit or file: every chat that touched it, on
// any machine, oldest first, with how each related to it. Reached from a
// chat's "In this chat". A file is named by its path; the chats may have
// touched a file of that path in more than one repository, and one opened
// from a chat shows that chat's repository alone until the reader asks for
// all. Only what the service found in exact shapes is here: a chat that
// touched it without naming it so is not.
let {
  kind,
  referenceKey,
  repository,
}: { kind: ReferenceKind; referenceKey: string; repository: string } = $props();
const pages = createInfiniteQuery(() => ({
  ...stableRead,
  queryKey: ["reference", kind, referenceKey],
  initialPageParam: 0,
  queryFn: ({ pageParam, signal }) => referencePage(kind, referenceKey, pageParam, signal),
  getNextPageParam: (last: { nextOffset: number | null }) => last.nextOffset ?? undefined,
}));
const all = $derived(pages.data?.pages.flatMap((page) => page.chats) ?? []);
// A file opened from one repository keeps to it until the reader widens it.
const shown = $derived<TouchingChat[]>(
  repository
    ? all.flatMap((entry) => {
        const references = entry.references.filter((item) => item.repository === repository);
        return references.length ? [{ ...entry, references }] : [];
      })
    : all,
);
const repositories = $derived([
  ...new Set(shown.flatMap((entry) => entry.references.map((item) => item.repository))),
]);
// A pull request's or issue's own page, from its key: github.com/owner/name#N.
const github = $derived.by(() => {
  if (kind !== "pull_request" && kind !== "issue") return undefined;
  const [address, number] = referenceKey.split("#");
  if (!address?.startsWith("github.com/") || !number) return undefined;
  return `https://${address}/${kind === "pull_request" ? "pull" : "issues"}/${number}`;
});
const count = (value: number): string =>
  `${value.toLocaleString()} ${value === 1 ? "chat" : "chats"}`;
</script>

<div class="rp-h">
  <span class="rp-i"><Icon icon={referenceIcons[kind]} size={20} /></span>
  <div class="rp-t">
    <h1 class="h1">{referenceTitle(kind, referenceKey)}</h1>
    <p class="meta">
      {#if pages.data}{count(shown.length)}{pages.hasNextPage ? " so far" : ""}{/if}
      {#each repositories as name (name)}{" · "}{repositoryName(name)}{/each}
      {#if repository}{" · "}<a class="a" href={referenceHref(kind, referenceKey)}>every repository</a>{/if}
      {#if pages.data}{" · "}<a class="a" href={graphHref({ kind, scope: kind === "file" || kind === "commit" ? repository || (repositories[0] ?? "") : "", key: referenceKey })}>Explore links</a>{/if}
      {#if github}{" · "}<a class="a" href={github} target="_blank" rel="noopener noreferrer">GitHub<Icon icon={ArrowSquareOutIcon} size={12} /></a>{/if}
    </p>
  </div>
</div>
<p class="meta rp-n">The chats Ragabond found naming it exactly, oldest first. Each opens at the message that shows how it touched it. A chat that touched it without naming it is not listed.</p>
<QueryError title="Couldn’t load the chats" query={pages} />
{#if pages.isPending}<Skeleton rows={3} />{/if}
{#if shown.length}
  <ReferenceChats chats={shown} />
{:else if pages.data && !pages.hasNextPage}
  <EmptyState card title="No chat names it">
    Ragabond found no chat naming <code class="rp-k">{referenceKey}</code>{repository ? ` in ${repositoryName(repository)}` : ""}.
  </EmptyState>
{/if}
{#if pages.hasNextPage}
  <button class="btn rp-more" type="button" disabled={pages.isFetchingNextPage} onclick={() => pages.fetchNextPage()}><Icon icon={CaretDownIcon} size={15} />{pages.isFetchingNextPage ? "Loading…" : "Show more"}</button>
{/if}

<style>
  .rp-h {
    display: flex;
    align-items: flex-start;
    gap: 14px;
  }
  .rp-i {
    display: inline-flex;
    flex: none;
    align-items: center;
    justify-content: center;
    width: 40px;
    height: 40px;
    border-radius: var(--radius-7);
    background: var(--surface-raised);
    color: var(--text-muted);
  }
  .rp-t {
    flex: 1;
    min-width: 0;
  }
  .rp-t .h1 {
    overflow-wrap: anywhere;
  }
  .rp-t .meta {
    margin: 4px 0 0;
  }
  .rp-t .meta a {
    display: inline-flex;
    align-items: center;
    gap: 3px;
  }
  .rp-n {
    margin: 14px 0 12px;
    font-size: 12.5px;
  }
  .rp-k {
    font: 12px var(--type-mono);
    overflow-wrap: anywhere;
  }
  .rp-more {
    align-self: flex-start;
    margin-top: 12px;
  }
</style>
