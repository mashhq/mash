<script lang="ts">
import KeyIcon from "phosphor-svelte/lib/KeyIcon";
import TerminalWindowIcon from "phosphor-svelte/lib/TerminalWindowIcon";
import WarningIcon from "phosphor-svelte/lib/WarningIcon";
import Icon from "$lib/components/Icon.svelte";
import { joinRefusals } from "../lib/server";
import CommandCopy from "./CommandCopy.svelte";

let { mode }: { mode: "join" | "admin" } = $props();
</script>

{#if mode === "join"}
  <section class="card sh" aria-label="Join from a terminal">
    <h3><Icon icon={TerminalWindowIcon} size={15} />Join from a terminal</h3>
    <p>On this computer, with the full join value. These options skip indexing and leave agent settings alone.</p>
    <CommandCopy text="mash init --join 'JOIN_STRING_FROM_SERVER' --no-index --no-agents" />
  </section>
  <section class="card sh" aria-label="Connect by hand">
    <h3><Icon icon={KeyIcon} size={15} />Connect by hand</h3>
    <p>No join string? Ask the server’s operator for the server URL, the group ID, a name for this computer (its node ID) and its own token.</p>
    <CommandCopy text="mash init --no-index --no-agents" />
    <p>Choose Connect to an existing Mash server, then enter the server URL, group ID, node ID and the name of the variable that holds the token.</p>
  </section>
  <section class="card sh" aria-label="When the server says no">
    <h3><Icon icon={WarningIcon} size={15} state="strong" />When the server says no</h3>
    <p>Mash shows why, and saves nothing.</p>
    <dl class="sh-why">
      <dt>Expired</dt><dd><Icon icon={WarningIcon} size={14} state="strong" /><span>{joinRefusals.expired}</span></dd>
      <dt>Already used</dt><dd><Icon icon={WarningIcon} size={14} state="strong" /><span>{joinRefusals.used}</span></dd>
      <dt>Replaced</dt><dd><Icon icon={WarningIcon} size={14} state="strong" /><span>{joinRefusals.revoked}</span></dd>
    </dl>
  </section>
{:else}
  <section class="card sh" aria-label="On a machine without an admin key">
    <h3><Icon icon={KeyIcon} size={15} />On a machine without an admin key</h3>
    <p>Every joined machine sees the server’s machines with its own credential, which can never change anything. To manage from it, choose Manage this server there and paste a key.</p>
  </section>
  <section class="card sh" aria-label="On the server machine">
    <h3><Icon icon={TerminalWindowIcon} size={15} />On the server machine</h3>
    <p>Make a key for another computer. It is printed once; the server keeps only its hash.</p>
    <CommandCopy text="mash-server --server-config /absolute/path/to/server.toml --add-admin NAME" />
    <p>Stop accepting a key, for example for a lost laptop.</p>
    <CommandCopy text="mash-server --server-config /absolute/path/to/server.toml --revoke-admin NAME" />
    <p>A server with several groups adds machines there, not in the dashboard.</p>
    <CommandCopy text="mash-server --add-node GROUP/NODE" />
  </section>
{/if}

<style>
  .sh {
    display: flex;
    flex-direction: column;
    gap: 12px;
    font-size: 13.5px;
    line-height: 1.5;
  }
  .sh > :global(*) {
    margin: 0;
  }
  h3 {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 13.5px;
    font-weight: var(--weight-strong);
    color: var(--text-strong);
  }
  .sh-why {
    display: grid;
    margin: 0;
  }
  .sh-why dt {
    padding-top: 10px;
    border-top: var(--border-divider);
    font-size: 12.5px;
    color: var(--text-muted);
  }
  .sh-why dd {
    display: flex;
    gap: 7px;
    margin: 2px 0 10px;
    color: var(--status-warn-text);
  }
  .sh-why dd :global(svg) {
    flex: none;
    margin-top: 3px;
  }
</style>
