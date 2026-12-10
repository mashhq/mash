// Made-up references into the demo's history, shared by its reflection's
// facts and writeup: each quote is a message of the demo, word for word.
import { chats } from "./history";

export const own = chats.filter((chat) => !chat.subagent);
/** Each machine is a source of its own, as the other Insights demos have it. */
const sourceOf = (chat_id: string): string =>
  `demo-${chats.find((chat) => chat.id === chat_id)?.machine ?? "laptop"}`;
export const ref = (chat_id: string) => ({ source_id: sourceOf(chat_id), chat_id });
export const quote = (chat_id: string, position: number, text: string) => ({
  ...ref(chat_id),
  message_id: `${chat_id}-${position}`,
  quote: text,
});

export const message = (chat_id: string, position: number) => ({
  ...ref(chat_id),
  message_id: `${chat_id}-${position}`,
});
