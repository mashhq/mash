// Reinstall the local plugin, preserving an admitted operation while the browser polls.
import type { Operation } from "./services.svelte";

export interface RepairPlan {
  machine: string;
  /** The build that checked the machine's setup; the reinstall is refused if it changed. */
  build: string;
}
export type RepairStage = { stage: "reinstalling" };
export interface RepairResult {
  ok: boolean;
  /** Which part failed, so the page can say what is still to do by hand. */
  failed: "reinstall" | null;
  message: string;
}
export interface RepairDeps {
  reinstall(machine: string, build: string, requestId: string): Promise<Operation>;
  serviceHistory(machine: string, signal: AbortSignal): Promise<Operation[]>;
  requestId(): string;
  sleep(ms: number, signal: AbortSignal): Promise<void>;
}

const POLL_MS = 2000;
function failure(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/** Run the fix, reporting each stage. It never throws: a failure is a result. */
export async function repairPlugin(
  plan: RepairPlan,
  deps: RepairDeps,
  onStage: (stage: RepairStage) => void,
  signal: AbortSignal,
): Promise<RepairResult> {
  try {
    onStage({ stage: "reinstalling" });
    const id = deps.requestId();
    let run: Operation | undefined = await deps.reinstall(plan.machine, plan.build, id);
    while (run?.outcome === "pending") {
      await deps.sleep(POLL_MS, signal);
      run = (await deps.serviceHistory(plan.machine, signal)).find(
        (item) => item.request.request_id === id,
      );
    }
    if (run?.outcome === "succeeded") return { ok: true, failed: null, message: run.message };
    return {
      ok: false,
      failed: "reinstall",
      message:
        run?.message ??
        `${plan.machine} no longer reports the reinstall. Check its agent setup again.`,
    };
  } catch (error) {
    return { ok: false, failed: "reinstall", message: failure(error) };
  }
}
