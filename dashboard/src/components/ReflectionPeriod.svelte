<script lang="ts">
import * as Select from "$lib/components/ui/select";
import type { Period } from "../lib/reflectionPeriod";

// Which month the reflection covers: this month so far, or one of the
// finished months before it.
let {
  choices,
  value,
  onchange,
}: { choices: readonly Period[]; value: Period; onchange: (period: Period) => void } = $props();
</script>

<Select.Root type="single" value={value.start} onValueChange={(start) => { const next = choices.find((choice) => choice.start === start); if (next) onchange(next); }}>
  <Select.Trigger aria-label="Month to reflect on">{value.label}</Select.Trigger>
  <Select.Content>{#each choices as choice (choice.start)}<Select.Item value={choice.start} label={choice.label} />{/each}</Select.Content>
</Select.Root>
