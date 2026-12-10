import { describe, expect, it } from "vitest";
import { releaseLine } from "./server";

describe("releaseLine", () => {
  it("names the server's release, its protocol and which side to upgrade", () => {
    expect(
      releaseLine({
        version: "0.5.0",
        protocol: 1,
        oldest_protocol: 0,
        compatibility: "compatible",
      }),
    ).toBe("Mash 0.5.0, protocol 1 · serves this machine");
    expect(releaseLine({ protocol: 1, oldest_protocol: 0, compatibility: "upgrade-service" })).toBe(
      "protocol 1 · older than this machine: upgrade the server first",
    );
  });
});
