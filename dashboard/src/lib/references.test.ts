import { describe, expect, it } from "vitest";
import {
  parseChatReferences,
  parseReferencePage,
  type Reference,
  referenceTitle,
  relationWord,
  shortName,
  strongestEvidence,
  summaryLine,
  touched,
} from "./references";
import { parseRoute, referenceHref } from "./route.svelte";

const store = "github.com/harbor-goods/storefront";
const row = (
  kind: Reference["kind"],
  key: string,
  relation: Reference["relation"],
  messageId: string,
  repository = store,
): Reference => ({ kind, key, relation, messageId, repository });

describe("a chat's references", () => {
  it("lists each identifier once, in first-touched order, strongest way first", () => {
    const items = touched([
      row("file", "src/auth/session.ts", "read", "m1"),
      row("pull_request", `${store}#214`, "mentioned", "m2"),
      row("file", "src/auth/session.ts", "edited", "m3"),
      row("pull_request", `${store}#214`, "made", "m4"),
      row("file", "src/auth/session.ts", "edited", "m5"),
    ]);
    expect(items.map((item) => item.key)).toEqual(["src/auth/session.ts", `${store}#214`]);
    expect(items[0]?.evidence).toEqual([
      { relation: "edited", messageId: "m3" },
      { relation: "read", messageId: "m1" },
    ]);
    expect(items[1]?.relations).toEqual(["made", "mentioned"]);
    expect(strongestEvidence(items)).toBe("m4");
  });

  it("keeps a path in two repositories apart", () => {
    const items = touched([
      row("file", "README.md", "read", "m1"),
      row("file", "README.md", "read", "m2", "github.com/harbor-goods/mobile-app"),
    ]);
    expect(items).toHaveLength(2);
  });

  it("sums them up in one line, a phrase a kind", () => {
    const items = touched([
      row("pull_request", `${store}#214`, "made", "m1"),
      row("commit", "8c41d07aa", "mentioned", "m2"),
      row("commit", "1234abc", "mentioned", "m2"),
      row("commit", "99ffee0", "mentioned", "m3"),
      ...Array.from({ length: 14 }, (_, index) => row("file", `f${index}.ts`, "edited", "m4")),
      row("file", "README.md", "read", "m5"),
    ]);
    expect(summaryLine(items)).toBe("Opened #214 · 3 commits · edited 14 files");
    expect(summaryLine(touched([row("commit", "8c41d07", "made", "m")]))).toBe("Committed 8c41d07");
    expect(summaryLine(touched([row("file", "a/b.ts", "read", "m")]))).toBe("Read b.ts");
    expect(summaryLine(touched([row("issue", `${store}#9`, "mentioned", "m")]))).toBe("#9");
    expect(summaryLine([])).toBe("");
  });

  it("names a reference short, in a heading and by how it was touched", () => {
    expect(shortName("pull_request", `${store}#214`)).toBe("#214");
    expect(shortName("commit", "8c41d07aa3")).toBe("8c41d07");
    expect(shortName("file", "src/auth/session.ts")).toBe("session.ts");
    expect(referenceTitle("issue", `${store}#9`)).toBe("Issue #9");
    expect(referenceTitle("file", "src/auth/session.ts")).toBe("File src/auth/session.ts");
    expect(relationWord("pull_request", "made")).toBe("opened");
    expect(relationWord("commit", "made")).toBe("committed");
    expect(relationWord("file", "mentioned")).toBe("mentioned");
  });

  it("reads the service's answers", () => {
    const found = parseChatReferences({
      chat_id: "chat",
      references: [
        { kind: "file", key: "a.ts", relation: "edited", message_id: "m", repository: store },
      ],
    });
    expect(found).toEqual({ references: [row("file", "a.ts", "edited", "m")], truncated: false });
    const page = parseReferencePage({
      chats: [
        {
          chat_id: "chat",
          provider: "codex",
          node_id: "workstation",
          title: "Fix the flaky checkout test",
          references: [
            {
              kind: "commit",
              key: "8c41d07",
              relation: "made",
              message_id: "m",
              repository: store,
            },
          ],
        },
      ],
      next_offset: 100,
    });
    expect(page.nextOffset).toBe(100);
    expect(page.chats[0]?.chat.machine).toBe("workstation");
    expect(page.chats[0]?.references[0]?.relations).toEqual(["made"]);
  });
});

describe("a reference's page address", () => {
  it("carries the kind, the key and a file's repository", () => {
    const href = referenceHref("file", "src/auth/session.ts", store);
    expect(parseRoute(href)).toEqual({
      page: "reference",
      kind: "file",
      key: "src/auth/session.ts",
      repository: store,
    });
    expect(parseRoute(referenceHref("pull_request", `${store}#214`))).toEqual({
      page: "reference",
      kind: "pull_request",
      key: `${store}#214`,
      repository: "",
    });
    expect(parseRoute("#/ref/branch/main").page).toBe("missing");
    expect(parseRoute("#/ref/commit").page).toBe("missing");
  });
});
