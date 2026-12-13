<script lang="ts">
import RobotIcon from "phosphor-svelte/lib/RobotIcon";
import Icon from "$lib/components/Icon.svelte";
import { agentInfo } from "../lib/agents";
import type { Agent } from "../lib/types";

// An agent's logo on a small tile in its brand colour, as Raycast shows app
// icons (see .mark in terminal.css). The logo is inline SVG; lib/agents.ts says why.
let { agent, size = "md" }: { agent: Agent; size?: "sm" | "md" | "lg" } = $props();
const info = $derived(agentInfo(agent));
</script>

<span class="mark" class:sm={size === "sm"} class:lg={size === "lg"} aria-hidden="true" style:background={info.tint} style:color={info.ink}>{#if info.logo}{@html info.logo}{:else}<Icon icon={RobotIcon} size={size === "sm" ? 14 : size === "lg" ? 28 : 20} />{/if}</span>
