import { describe, expect, it } from "vitest";
import { storyBackground } from "../stories/fixtures";
import { backgroundLine, estimateSentence, exclusionLabel, spendLine } from "./background";

describe("background annotation's quiet line", () => {
  it("says where it stands in a few words, and nothing when off", () => {
    expect(backgroundLine(undefined)).toBe("");
    expect(backgroundLine(storyBackground({ state: "off" }))).toBe("");
    expect(backgroundLine(storyBackground())).toBe("Noting 1 chat, 14 more quiet chats left.");
    expect(backgroundLine(storyBackground({ state: "waiting", sending: [], active: 0 }))).toBe(
      "Up to date.",
    );
    expect(backgroundLine(storyBackground({ state: "unapproved" }))).toContain("approve");
    expect(
      backgroundLine(
        storyBackground({
          state: "paused",
          paused: { by: "service", reason: "The model service limited requests.", at: 1 },
        }),
      ),
    ).toBe("Paused by the service: The model service limited requests.");
    expect(
      backgroundLine(storyBackground({ state: "paused", paused: { by: "person", at: 1 } })),
    ).toBe("Paused.");
  });

  it("shows spend against its limit and the estimate as one sentence", () => {
    expect(spendLine(storyBackground().today)).toBe(
      "about 47k tokens of 200k tokens, $0.03 charged of $0.50",
    );
    expect(
      spendLine({
        input_tokens: 1000,
        output_tokens: 0,
        cost_usd: 0.2,
        cost_estimated: true,
        limit: 5000,
      }),
    ).toBe("about 1k tokens of 5k tokens, about $0.20");
    expect(
      estimateSentence({
        token: "t",
        annotator_version: 2,
        model: "m",
        service: "openrouter.ai",
        chats: 120,
        measured: 120,
        input_tokens: 400_000,
        output_tokens: 80_000,
        cost_usd: 0.4,
        daily_token_limit: 200_000,
        monthly_token_limit: 2_000_000,
        idle_minutes: 60,
        days: 3,
      }),
    ).toBe(
      "120 chats to openrouter.ai, about 480k tokens, about $0.40, over about 3 days at your daily limit, each once it has been quiet for 60 minutes.",
    );
    expect(exclusionLabel({ kind: "agent", value: "cursor" }, () => "Cursor")).toBe(
      "Agent: Cursor",
    );
    expect(exclusionLabel({ kind: "project", value: "k", label: "private" }, () => "")).toBe(
      "Project: private",
    );
  });
});
