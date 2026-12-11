import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import {
  agentHref,
  chatHref,
  fleetHref,
  machineHref,
  parseRoute,
  projectHref,
  recordHref,
  recordsHref,
  searchHref,
  settingsHref,
  traceHref,
} from "./route.svelte";

// What the Raycast extension needs from Mash, read as a file because it
// lives outside the dashboard.
const raycast = JSON.parse(
  readFileSync(new URL("../../../raycast/contract.json", import.meta.url), "utf8"),
) as { links: { name: string; route: string; page: string }[] };

describe("routes", () => {
  // The Raycast extension is released on its own and opens these routes
  // through mash:// links; raycast/contract.json lists them.
  it("opens every route the Raycast extension links to on its page", () => {
    expect(raycast.links.length).toBeGreaterThan(0);
    for (const link of raycast.links)
      expect(parseRoute(link.route).page, link.name).toBe(link.page);
    const match = raycast.links.find((link) => link.name === "match-on-another-machine");
    expect(parseRoute(match?.route ?? "")).toMatchObject({
      id: "chat-1",
      node: "laptop",
      message: "m-2",
    });
    const search = raycast.links.find((link) => link.name === "search");
    expect(parseRoute(search?.route ?? "")).toEqual({
      page: "search",
      params: "q=invoice+exports",
    });
  });

  it("round-trips record identities and filtered return routes without external back links", () => {
    const back = recordsHref(
      new URLSearchParams({
        q: "port & timeout",
        kind: "preference",
        node: "node/a",
        offset: "20",
      }),
    );
    expect(parseRoute(back)).toEqual({
      page: "records",
      params: back.slice(back.indexOf("?") + 1),
    });
    expect(parseRoute(recordHref("id/one?two", "node & one", back))).toEqual({
      page: "record",
      id: "id/one?two",
      node: "node & one",
      back,
    });
    expect(parseRoute(recordHref("id", "", "javascript:alert(1)"))).toEqual({
      page: "record",
      id: "id",
      node: "",
      back: "#/records",
    });
    expect(parseRoute("#/record/%ZZ")).toEqual({ page: "missing" });
    // The queue is its own page, not a filter of the list or a record's id.
    expect(parseRoute("#/records/review")).toEqual({ page: "review" });
    expect(parseRoute("#/records/elsewhere")).toEqual({ page: "missing" });
  });
  it("round-trips chat ids, including ones that need escaping", () => {
    for (const id of ["backfill", "a b/c?d"]) {
      expect(parseRoute(chatHref(id, "machine & one", "message/2"))).toEqual({
        page: "chat",
        id,
        node: "machine & one",
        message: "message/2",
      });
    }
  });
  it("opens a chat's trace at its own address and returns to the message being read", () => {
    expect(parseRoute(traceHref("a b/c?d", "machine & one", "message/2"))).toEqual({
      page: "chat",
      id: "a b/c?d",
      node: "machine & one",
      message: "message/2",
      trace: true,
    });
    expect(parseRoute("#/chat/chat?node=local&view=other")).toEqual({
      page: "chat",
      id: "chat",
      node: "local",
      message: "",
    });
  });
  it("retains machine identity through an earlier shared link", () => {
    expect(parseRoute("#/chat/chat?node=local&message=source&shared=true")).toEqual({
      page: "chat",
      id: "chat",
      node: "local",
      message: "source",
    });
  });

  it("opens the overview with no route and reports unknown ones", () => {
    for (const hash of ["", "#", "#/"]) expect(parseRoute(hash)).toEqual({ page: "overview" });
    for (const hash of ["#/chat/", "#/elsewhere", "#/chat/%ZZ", "#/project", "#/agent/"])
      expect(parseRoute(hash)).toEqual({ page: "missing" });
  });
});

describe("browse pages", () => {
  it("round-trips names that need escaping", () => {
    expect(parseRoute(projectHref("/home/me/a b & c"))).toEqual({
      page: "project",
      name: "/home/me/a b & c",
    });
    expect(parseRoute(machineHref("dev mac/1"))).toEqual({ page: "machine", id: "dev mac/1" });
    expect(parseRoute(agentHref("claude-code"))).toEqual({ page: "agent", agent: "claude-code" });
    expect(parseRoute(fleetHref())).toEqual({ page: "fleet", action: "" });
    expect(parseRoute(fleetHref("watch-start"))).toEqual({ page: "fleet", action: "watch-start" });
  });
  it("keeps a search in its address", () => {
    expect(parseRoute(searchHref())).toEqual({ page: "search", params: "" });
    expect(parseRoute(searchHref({ q: "port & timeout", machine: "xenia" }))).toEqual({
      page: "search",
      params: "q=port+%26+timeout&machine=xenia",
    });
  });
  it("sends earlier dashboards' list routes to the pages that replaced them", () => {
    expect(parseRoute("#/recent")).toEqual({ page: "search", params: "" });
    expect(parseRoute("#/recent?page=3")).toEqual({ page: "search", params: "" });
    expect(parseRoute("#/continue")).toEqual({ page: "history" });
    for (const page of ["projects", "agents", "machines", "console", "settings", "history"])
      expect(parseRoute(`#/${page}`)).toEqual({ page });
  });
});

it("reads the settings section to show", () => {
  expect(parseRoute(settingsHref("assistant"))).toEqual({ page: "settings", section: "assistant" });
  expect(parseRoute("#/settings?")).toEqual({ page: "settings" });
  expect(settingsHref()).toBe("#/settings");
});

it("sends the old index status route to services", () => {
  expect(parseRoute("#/status")).toEqual({ page: "services", params: "" });
});
