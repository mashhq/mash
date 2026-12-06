import { describe, expect, it } from "vitest";
import type { Machine, Service } from "./services.svelte";
import { dependents, machineMap, placeHref } from "./topology";

function service(id: string, kind: Service["kind"], state: Service["state"] = "healthy"): Service {
  return {
    id,
    name: id,
    kind,
    state,
    summary: state,
    checked_at: 1,
    pid: null,
    actions: [],
    control_note: "",
    diagnostics: [],
    logs_available: false,
    control_revision: null,
    compatibility: null,
  };
}
function machine(services: Service[], reachable = true): Machine {
  return { id: "laptop", platform: "macos", checked_at: 1, reachable, services, warnings: [] };
}
const pipeline = [
  service("watcher-leadership", "watcher"),
  service("server", "server"),
  service("qdrant", "qdrant"),
  service("runtime-1", "mcp"),
  service("runtime-2", "mcp"),
];

describe("the services map", () => {
  it("places each reported service and connects only places that are present", () => {
    const map = machineMap(machine(pipeline));
    expect([...map.places.keys()].sort()).toEqual(
      ["histories", "indexing", "mcp", "search", "server"].sort(),
    );
    expect(map.places.get("mcp")?.summary).toBe("2 sessions");
    expect(map.edges.map((edge) => `${edge.from}>${edge.to}:${edge.verb}`)).toEqual([
      "histories>indexing:reads",
      "indexing>server:uploads",
      "mcp>server:queries",
      "server>search:builds",
    ]);
    expect(map.edges.every((edge) => edge.state === "ok")).toBe(true);
  });

  it("draws uploads only for a machine that reports the server", () => {
    const sharing = machineMap(machine([...pipeline, service("server", "server")]));
    expect(sharing.edges.some((edge) => edge.to === "server" && edge.verb === "uploads")).toBe(
      true,
    );
    const alone = machineMap(machine(pipeline.filter((entry) => entry.kind !== "server")));
    expect(alone.places.has("server")).toBe(false);
    expect(alone.edges.some((edge) => edge.to === "server")).toBe(false);
  });

  it("marks readers affected by an unavailable server", () => {
    const map = machineMap(
      machine([
        ...pipeline.filter((entry) => entry.kind !== "server"),
        service("server", "server", "stopped"),
      ]),
    );
    expect(map.edges.filter((edge) => edge.state === "broken").map((edge) => edge.from)).toEqual([
      "indexing",
      "mcp",
    ]);
    expect(map.places.get("mcp")?.state).toBe("healthy");
    expect(map.places.get("mcp")?.affectedBy).toBe("server");
    expect(dependents(map, "server").map((place) => place.id)).toEqual(["mcp"]);
    // A fault upstream of search leaves the readers' connection alone.
    expect(map.places.get("indexing")?.affectedBy).toBeNull();
  });

  it("does not call a connection broken when the far end's state is unknown", () => {
    const map = machineMap(
      machine([
        ...pipeline.filter((entry) => entry.kind !== "server"),
        service("server", "server", "unknown"),
      ]),
    );
    expect(map.edges.find((edge) => edge.to === "server")?.state).toBe("unconfirmed");
  });

  it("does not count an agent's out-of-date session against its place", () => {
    const old = { ...service("runtime-3", "mcp", "degraded"), summary: "Older build" };
    const map = machineMap(machine([...pipeline, old]));
    expect(map.places.get("mcp")?.state).toBe("healthy");
    expect(map.places.get("mcp")?.summary).toBe("3 sessions · reconnect to update");
  });

  it("gives no verdict for a place whose only row is not a fault", () => {
    const optional = service("watcher-leadership", "watcher", "stopped");
    const map = machineMap(machine([optional, service("server", "server")]));
    expect(map.places.get("indexing")?.state).toBeNull();
    expect(map.edges.find((edge) => edge.to === "indexing")?.state).toBe("ok");
  });

  it("shows nothing it was not told about for a machine that did not answer", () => {
    const map = machineMap(machine([], false));
    expect(map.places.size).toBe(0);
    expect(map.edges).toEqual([]);
  });

  it("links to a place on a machine", () => {
    expect(placeHref("laptop", "search")).toBe("#/services?machine=laptop&place=search");
    expect(placeHref("")).toBe("#/services?");
  });
});

describe("the server's search index on the map", () => {
  it("is drawn only beside a server, with no state, and its connection is not confirmed", () => {
    const withServer = pipeline;
    const map = machineMap(machine(withServer), null);
    const search = map.places.get("search");
    expect(search?.state).toBeNull();
    expect(search?.summary).toBe("State not reported");
    expect(map.edges.find((edge) => edge.to === "search")).toMatchObject({
      from: "server",
      verb: "builds",
      state: "unconfirmed",
    });
    // Asked for without a server on the machine, it is not drawn.
    expect(
      machineMap(
        machine(pipeline.filter((entry) => entry.kind !== "server" && entry.kind !== "qdrant")),
        null,
      ).places.has("search"),
    ).toBe(false);
    // And not drawn when the server reported nothing.
    expect(
      machineMap(machine(withServer.filter((entry) => entry.kind !== "qdrant"))).places.has(
        "search",
      ),
    ).toBe(false);
  });
});

describe("the server's search index once the server reports it", () => {
  const withServer = pipeline;
  it("is healthy and confirmed when every machine is ready", () => {
    const map = machineMap(machine(withServer), {
      state: "ready",
      machines: [],
      summary: "Ready · 3 machines",
    });
    expect(map.places.get("search")).toMatchObject({
      state: "healthy",
      summary: "Ready · 3 machines",
    });
    expect(map.places.get("search")?.unreported).toBeUndefined();
    expect(map.edges.find((edge) => edge.to === "search")?.state).toBe("ok");
  });
  it("is degraded, not broken, while it catches up", () => {
    const map = machineMap(machine(withServer), {
      state: "stale",
      machines: ["workstation"],
      summary: "Catching up with workstation",
    });
    expect(map.places.get("search")?.state).toBe("degraded");
    expect(map.edges.find((edge) => edge.to === "search")?.state).toBe("unconfirmed");
  });
});
