import { describe, expect, it } from "vitest";
import { memoryHandoff, skillDraft } from "./insightActions";

const evidence = [
  {
    source_id: "source-a",
    node: "laptop",
    chat_id: "chat-a",
    message_id: "message-a",
    quote: "Run the focused tests.",
  },
];
describe("instruction actions", () => {
  it("preserves the proposed instruction and exact evidence in a confirmation handoff", () => {
    const handoff = memoryHandoff("Run the focused tests.", evidence);
    expect(handoff).toContain("/mash:save-memory");
    expect(handoff).toContain("ask for confirmation before saving");
    expect(handoff).toContain("Run the focused tests.");
    expect(handoff).toContain(JSON.stringify(evidence, null, 2));
  });
  it("creates an editable skill with valid quoted metadata and source identities", () => {
    const draft = skillDraft('Tests: "focused"', "Run the focused tests.", evidence);
    expect(draft).toContain("name: tests-focused");
    expect(draft).toContain('description: "Use when applying tests: \\"focused\\"."');
    expect(draft).toContain("## When to use");
    expect(draft).toContain(JSON.stringify(evidence, null, 2));
  });
});
