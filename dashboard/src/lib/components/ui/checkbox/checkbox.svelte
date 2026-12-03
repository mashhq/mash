<script lang="ts">
import { Checkbox as CheckboxPrimitive } from "bits-ui";
import CheckIcon from "phosphor-svelte/lib/CheckIcon";
import MinusIcon from "phosphor-svelte/lib/MinusIcon";
import Icon from "$lib/components/Icon.svelte";
import { cn, type WithoutChildrenOrChild } from "$lib/utils.js";

let {
  ref = $bindable(null),
  checked = $bindable(false),
  indeterminate = $bindable(false),
  class: className,
  ...restProps
}: WithoutChildrenOrChild<CheckboxPrimitive.RootProps> = $props();
</script>

<CheckboxPrimitive.Root
	bind:ref
	data-slot="checkbox"
	class={cn(
		"flex size-5 shrink-0 items-center justify-center rounded-(--radius-2) border-(length:--stroke-strong) border-solid border-(--line-strong) bg-(--surface-field) text-(--text-body) data-checked:bg-(--action-bg) data-checked:text-(--text-on-accent) disabled:opacity-50",
		className
	)}
	bind:checked
	bind:indeterminate
	{...restProps}
>
	{#snippet children({ checked, indeterminate })}
		<div
			data-slot="checkbox-indicator"
			class="[&>svg]:size-3.5 grid place-content-center text-current transition-none"
		>
			{#if checked}
				<Icon icon={CheckIcon} size={14} state="on" />
			{:else if indeterminate}
				<Icon icon={MinusIcon} size={14} />
			{/if}
		</div>
	{/snippet}
</CheckboxPrimitive.Root>
