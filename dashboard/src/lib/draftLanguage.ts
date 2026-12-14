import { type Highlight, isDiff, isJson } from "./codeLanguage";
import type { Automation } from "./reflection";

/** Use explicit interpreter declarations, never guess a script from its title. */
export function draftLanguage(automation: Automation["automation"]): Highlight | undefined {
  if (["agents_md_rule", "skill", "memory"].includes(automation.kind)) return "markdown";
  const text = automation.draft;
  if (isDiff(text)) return "diff";
  if (isJson(text)) return "json";
  const interpreter = text.match(/^#!\s*(?:\/\S*\/)?(?:env\s+(?:-S\s+)?)?([\w.-]+)/)?.[1];
  if (!interpreter) return undefined;
  if (/^(sh|bash|dash|zsh|ksh)$/.test(interpreter)) return "shellscript";
  if (/^python(?:\d+(?:\.\d+)*)?$/.test(interpreter)) return "python";
  if (/^(node|nodejs|deno|bun)$/.test(interpreter)) return "javascript";
  if (interpreter === "ruby") return "ruby";
  if (interpreter === "pwsh") return "powershell";
  return undefined;
}
