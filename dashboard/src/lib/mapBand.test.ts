import { describe, expect, it } from "vitest";
import { bandCards, bandWords, publishes, publishVerb } from "./mapBand";
import type { Machine as SharedMachine } from "./server";
import { serverReport } from "./serverStatus";

const NOW = 1_800_000_000;
const joined = (node: string, uploadedAgo?: number): SharedMachine =>
  ({
    group_id: "harbor",
    node_id: node,
    state: "joined",
    delete_waiting: false,
    ...(uploadedAgo === undefined
      ? {}
      : {
          published: {
            chats: 1,
            messages: 1,
            instance: "i",
            last_synced_at: new Date((NOW - uploadedAgo) * 1000).toISOString(),
          },
        }),
  }) as SharedMachine;
const report = serverReport({
  admin_key: false,
  may_change: false,
  server: "https://mash.harbor.example",
  status: {
    build: "b",
    group_id: "harbor",
    now: NOW,
    restart_needed: false,
    started_at: NOW,
    machines: [joined("laptop", 60), joined("workstation", 600), joined("studio")],
  },
});

/** One card by name, failing the test when it is missing. */
function card(cards: ReturnType<typeof bandCards>, id: string) {
  const found = cards.find((entry) => entry.id === id);
  if (!found) throw new Error(`no card for ${id}`);
  return found;
}

describe("the services map's shared band", () => {
  it("shows server-reported publication without remote service controls", () => {
    const cards = bandCards(report, "laptop");
    expect(cards.map((entry) => entry.id)).toEqual(["studio", "workstation"]);
    expect(publishes(card(cards, "workstation"))).toBe(true);
    expect(publishes(card(cards, "studio"))).toBe(false);
    expect(bandCards({ kind: "none" }, "laptop")).toEqual([]);
  });

  it("says what it knows of the server and of this machine's last upload", () => {
    expect(bandWords(report)).toBe("through the Mash server at https://mash.harbor.example");
    expect(bandWords({ kind: "none" })).toBe("Mash server address not reported");
    expect(bandWords({ kind: "unreachable", address: "x", message: "m" })).toBe(
      "the Mash server didn't report its status",
    );
    const own =
      report.kind === "reported" ? report.machines.find((m) => m.id === "laptop") : undefined;
    expect(publishVerb("publishes", own, NOW)).toBe("publishes · 1m ago");
    expect(publishVerb("publishes", undefined, NOW)).toBe("publishes");
  });
});
