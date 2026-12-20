<script lang="ts">
import KeyIcon from "phosphor-svelte/lib/KeyIcon";
import TerminalWindowIcon from "phosphor-svelte/lib/TerminalWindowIcon";
import Icon from "$lib/components/Icon.svelte";
import CommandCopy from "./CommandCopy.svelte";

let { mode }: { mode: "join" | "admin" } = $props();
</script>

{#if mode === "join"}
  <section class="card sh" aria-label="Connect another computer">
    <h3><Icon icon={KeyIcon} size={15} />Who can approve this?</h3>
    <p>Someone with an admin key for the server can approve the request from its Machines page. The request expires after 10 minutes.</p>
    <p>Review which histories to index after connecting. Connecting by itself sends no history.</p>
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
</style>
