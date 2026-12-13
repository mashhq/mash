<script lang="ts">
import { type Setup, setupChain } from "../lib/agentSetup";
import { agentInfo, agents } from "../lib/agents";
import type { Tone } from "../lib/tone";
import AgentMark from "./AgentMark.svelte";
import ToneIcon from "./ToneIcon.svelte";

// Each agent's setup check by check, said once: a part that is fine is one
// line; a part that needs something, or that only the agent can verify, adds
// what the check found and what would put it right.
let { setup }: { setup: Setup } = $props();
const word = {
  ok: "ok",
  attention: "needs attention",
  unverified: "only the agent can verify this",
} as const;
const tone: Record<keyof typeof word, Tone> = { ok: "ok", attention: "warn", unverified: "idle" };
const expected = $derived(setup.agents.filter((agent) => agent.expected));
const absent = $derived(setup.agents.filter((agent) => !agent.expected));
</script>

{#each expected as agent (agent.agent)}
  <div class="ac">
    <p class="ac-n"><AgentMark agent={agent.agent} size="sm" /><strong>{agentInfo(agent.agent).name}</strong></p>
    <ul>
      {#each setupChain(agent) as part (part.label)}
        <li>
          <span class="ac-p"><ToneIcon tone={tone[part.state]} size={13} /><span>{part.label}</span><span class="ac-w">{word[part.state]}</span></span>
          {#each part.notes as note (note.message)}
            <span class="ac-note">{note.message}{#if note.remediation && part.state === "attention"}{" "}{note.remediation}{/if}</span>
          {/each}
        </li>
      {/each}
    </ul>
  </div>
{/each}
{#if absent.length}<p class="meta">Not set up on this machine: {absent.map((agent) => agentInfo(agent.agent).name).join(", ")}.</p>{/if}

<style>
  .ac {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .ac-n {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0;
  }
  .ac-n strong {
    font-weight: var(--weight-label);
    color: var(--text-strong);
  }
  ul {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin: 0;
    padding: 0 0 0 30px;
    list-style: none;
  }
  li {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .ac-p {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .ac-w {
    color: var(--text-muted);
  }
  .ac-note {
    padding-left: 19px;
    font-size: 12.5px;
    color: var(--text-muted);
    overflow-wrap: anywhere;
  }
</style>
