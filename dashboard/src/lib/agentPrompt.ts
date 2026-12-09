// Starting a new chat in an agent's desktop app with a prompt already typed.
// Nothing is sent by itself: the app opens with the text in its box, and the
// reader decides. The prompt can always be copied instead, for a terminal.
//
// UNVERIFIED: unlike the links in crates/mash-dash/src/open_in/links.rs,
// these two new-chat links have not yet been tried against the apps' own
// link handlers. Confirm them there before relying on them.

export interface PromptLink {
  readonly agent: "claude-code" | "codex";
  /** The app's name as a button says it. */
  readonly app: string;
  readonly url: string;
}

/** Links that open each app's new chat with `prompt` filled in. */
export function promptLinks(prompt: string): readonly PromptLink[] {
  const text = encodeURIComponent(prompt);
  return [
    { agent: "claude-code", app: "Claude Code", url: `claude://code/new?q=${text}` },
    { agent: "codex", app: "Codex", url: `codex://new?prompt=${text}` },
  ];
}
