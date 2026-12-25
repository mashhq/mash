<script lang="ts">
import ArrowRightIcon from "phosphor-svelte/lib/ArrowRightIcon";
import type { Snippet } from "svelte";
import Icon from "$lib/components/Icon.svelte";
import type { Fix, Issue } from "../lib/health";
import { type Problem, servicesHref } from "../lib/services.svelte";
import CommandCopy from "./CommandCopy.svelte";
import ToneIcon from "./ToneIcon.svelte";

// One thing that needs doing: a sentence saying what is wrong, then the one
// fix. A page that can do the fix itself draws it: `plugin` reinstalls a
// plugin, `service` starts or restarts a service. Otherwise the fix is the
// command to run, the step to take, or the page to go to.
let {
  issue,
  plugin,
  service,
}: {
  issue: Issue;
  plugin?: Snippet<[Extract<Fix, { kind: "plugin" }>]> | undefined;
  service?: Snippet<[Problem]> | undefined;
} = $props();
</script>

<div class="iss" role="group" aria-label={issue.text}>
  <p class="iss-t"><ToneIcon tone={issue.tone} size={15} /><span>{issue.text}</span></p>
  <div class="iss-f">
    {#if issue.fix.kind === "plugin" && plugin}
      {@render plugin(issue.fix)}
    {:else if issue.fix.kind === "service" && service}
      {@render service(issue.fix.problem)}
    {:else if issue.fix.kind === "command"}
      <CommandCopy text={issue.fix.command} />
      {#if issue.fix.after}<p class="meta">{issue.fix.after}</p>{/if}
    {:else if issue.fix.kind === "step"}
      <p>{issue.fix.text}</p>
    {:else if issue.fix.kind === "link"}
      <a class="btn sm p" href={issue.fix.href}>{issue.fix.label}<Icon icon={ArrowRightIcon} size={14} state="strong" /></a>
    {:else if issue.fix.kind === "plugin"}
      <CommandCopy text={issue.fix.byHand.command ?? "mash init --yes --no-index"} />
      <p class="meta">Run it on {issue.fix.machine} after updating Ragabond there, then restart the agent.</p>
    {:else}
      {@const problem = issue.fix.problem}
      <p>{problem.fix}</p>
      {#if problem.service}<a class="btn sm" href={servicesHref(problem.machine.id, problem.service.id)}>Open {problem.service.name}<Icon icon={ArrowRightIcon} size={14} /></a>{/if}
    {/if}
  </div>
</div>

<style>
  /* A raised card with a butter ring, as every next step in the dashboard is. */
  .iss {
    display: flex;
    flex-direction: column;
    gap: 10px;
    min-width: 0;
    padding: 14px 16px;
    border-radius: var(--radius-8);
    background: var(--surface-raised);
    box-shadow:
      0 0 0 1px var(--memory-ring),
      var(--memory-glow);
  }
  .iss-t {
    display: flex;
    align-items: flex-start;
    gap: 9px;
    margin: 0;
    font-size: 14px;
    line-height: 1.45;
    color: var(--text-strong);
    overflow-wrap: anywhere;
  }
  .iss-t > :global(.tone-i) {
    flex: none;
    margin-top: 2px;
  }
  .iss-f {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 8px;
    min-width: 0;
    padding-left: 24px;
    font-size: 13.5px;
    color: var(--text-body);
  }
  .iss-f > :global(*) {
    max-width: 100%;
  }
  .iss-f > :global(.cc) {
    align-self: stretch;
  }
  .iss-f p {
    margin: 0;
  }
  .iss-f .btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
</style>
