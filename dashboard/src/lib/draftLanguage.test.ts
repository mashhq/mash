import { describe, expect, it } from "vitest";
import { draftLanguage } from "./draftLanguage";
import type { Automation } from "./reflection";

const draft = (text: string, kind: Automation["automation"]["kind"] = "script") =>
  draftLanguage({ kind, draft: text, title: "A shell script", detail: "A draft to copy" });

describe("reflection draft languages", () => {
  it("uses the declared interpreter, including env and versioned Python", () => {
    expect(draft("#!/usr/bin/env sh\nset -eu\n")).toBe("shellscript");
    expect(draft("#!/bin/bash\nprintf '%s' hello")).toBe("shellscript");
    expect(draft("#!/usr/bin/env -S python3.12 -u\nprint('hello')")).toBe("python");
    expect(draft("#!/usr/bin/node\nconsole.log('hello')")).toBe("javascript");
  });
  it("colours structured hooks and written instructions", () => {
    expect(draft('{"hooks": []}', "hook")).toBe("json");
    expect(draft("# Instructions\nUse `just test`.", "skill")).toBe("markdown");
    expect(draft("--- a/AGENTS.md\n+++ b/AGENTS.md\n+Run tests")).toBe("diff");
  });
  it("does not infer a language from a title or unsupported interpreter", () => {
    expect(draft("loc:\n    tokei")).toBeUndefined();
    expect(draft("#!/usr/bin/unknown\nhello")).toBeUndefined();
  });
});
