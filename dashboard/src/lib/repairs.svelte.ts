import type { RepairResult } from "./pluginRepair";

/**
 * What the plugin fix did, per machine. It outlives the issue once a check
 * finds the plugin current, because restarting the agents is still to do,
 * and it is shared by every page that offers the fix.
 */
export const repairs = $state<Record<string, RepairResult>>({});

export function setRepair(machine: string, result: RepairResult | undefined): void {
  if (result) repairs[machine] = result;
  else delete repairs[machine];
}
