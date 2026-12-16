<script lang="ts">
import * as Dialog from "$lib/components/ui/dialog";
import { Switch } from "$lib/components/ui/switch";
import {
  blocked,
  type Estimate,
  estimateLine,
  groupsTopics,
  subjectsLine,
  topicsLine,
} from "../lib/annotations";

// The estimate before an annotation run: what would be sent to which model
// service and about what it costs, with what is skipped. Nothing is sent
// until the person presses the button that names the number of chats.
export type Estimating =
  | { readonly state: "loading" }
  | { readonly state: "failed"; readonly message: string }
  | { readonly state: "ready"; readonly estimate: Estimate };

let {
  open = $bindable(false),
  estimating,
  retry = $bindable(false),
  starting = false,
  failure = "",
  onstart,
}: {
  open?: boolean;
  estimating: Estimating;
  /** Whether chats that failed before are sent again. */
  retry?: boolean;
  starting?: boolean;
  /** Why the run did not start. */
  failure?: string;
  onstart: () => void;
} = $props();
const estimate = $derived(estimating.state === "ready" ? estimating.estimate : undefined);
const refused = $derived(estimate ? blocked(estimate) : undefined);
</script>

<Dialog.Root bind:open>
  <Dialog.Content class="h-fit w-[min(520px,94vw)] p-5" aria-describedby={undefined}>
    <Dialog.Title>Annotate chats</Dialog.Title>
    <p class="an-q">For each chat, a model notes its goal, how it ended, where it got stuck and the choices you made, each citing the message it rests on, and from those notes writes a summary of a chat with chapters and a name for each chapter.</p>
    {#if estimating.state === "loading"}
      <p class="an-q" role="status">Estimating…</p>
    {:else if estimating.state === "failed"}
      <p class="an-f" role="alert">{estimating.message}</p>
    {:else if estimate}
      <p class="an-e">{estimateLine(estimate)}</p>
      {#if topicsLine(estimate)}<p class="an-q">{topicsLine(estimate)}</p>{/if}
      {#if subjectsLine(estimate)}<p class="an-q">{subjectsLine(estimate)}</p>{/if}
      <p class="an-q">Model <code>{estimate.model}</code>. Each chat's dialogue is sent once, masked; nothing is retried.</p>
      {#if estimate.failed_before}
        <label class="an-r"><Switch bind:checked={retry} aria-label="Send the chats that failed before again" /><span>Send the {estimate.failed_before.toLocaleString()} that failed before again</span></label>
      {/if}
      {#if refused}<p class="an-f" role="alert">{refused}</p>{/if}
    {/if}
    {#if failure}<p class="an-f" role="alert">{failure}</p>{/if}
    <div class="an-a">
      <Dialog.Close class="btn">Cancel</Dialog.Close>
      <button class="btn p" type="button" disabled={!estimate || !!refused || starting || (estimate.to_annotate + estimate.excluded === 0 && !groupsTopics(estimate))} onclick={onstart}>
        {starting ? "Starting…" : estimate ? (estimate.to_annotate === 0 && groupsTopics(estimate) ? "Group topics" : `Annotate ${estimate.to_annotate.toLocaleString()} chat${estimate.to_annotate === 1 ? "" : "s"}`) : "Annotate"}
      </button>
    </div>
  </Dialog.Content>
</Dialog.Root>

<style>
  .an-q,
  .an-e {
    margin: 10px 0;
    color: var(--text-muted);
    font-size: 13px;
    line-height: 1.5;
  }
  .an-e {
    color: var(--text-strong);
  }
  .an-q code {
    overflow-wrap: anywhere;
    color: var(--text-strong);
  }
  .an-r {
    display: flex;
    align-items: center;
    gap: 10px;
    color: var(--text-muted);
    font-size: 13px;
  }
  .an-f {
    margin: 12px 0 0;
    color: var(--status-bad-text);
    font-size: 13px;
  }
  .an-a {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 18px;
  }
</style>
