import { describe, expect, it, vi } from "vitest";
import { type RepairDeps, repairPlugin } from "./pluginRepair";
import type { Operation } from "./services.svelte";

function operation(outcome: Operation["outcome"]): Operation {
  return {
    request: {
      machine: "local",
      service: "agent-plugins",
      action: "reinstall_plugin",
      request_id: "request",
      control_revision: "build",
    },
    requested_at: 1,
    completed_at: null,
    outcome,
    message: "Plugin current",
  };
}
function dependencies(): RepairDeps {
  return {
    requestId: () => "request",
    sleep: async () => {},
    reinstall: vi.fn(async () => operation("pending")),
    serviceHistory: vi.fn(async () => [operation("succeeded")]),
  };
}
describe("local plugin repair", () => {
  const plan = { machine: "local", build: "build" };
  const signal = new AbortController().signal;
  it("submits once against the checked build, then reads its receipt", async () => {
    const deps = dependencies();
    expect(await repairPlugin(plan, deps, () => {}, signal)).toEqual({
      ok: true,
      failed: null,
      message: "Plugin current",
    });
    expect(deps.reinstall).toHaveBeenCalledExactlyOnceWith("local", "build", "request");
    expect(deps.serviceHistory).toHaveBeenCalledOnce();
  });
  it("does not resubmit an ambiguous mutation", async () => {
    const deps = dependencies();
    deps.reinstall = vi.fn(async () => {
      throw new Error("Outcome unknown; check setup");
    });
    expect(await repairPlugin(plan, deps, () => {}, signal)).toMatchObject({
      ok: false,
      failed: "reinstall",
      message: "Outcome unknown; check setup",
    });
    expect(deps.reinstall).toHaveBeenCalledOnce();
    expect(deps.serviceHistory).not.toHaveBeenCalled();
  });
  it("reports a missing receipt without resubmitting", async () => {
    const deps = dependencies();
    deps.serviceHistory = vi.fn(async () => []);
    expect(await repairPlugin(plan, deps, () => {}, signal)).toMatchObject({
      ok: false,
      failed: "reinstall",
    });
    expect(deps.reinstall).toHaveBeenCalledOnce();
  });
});
