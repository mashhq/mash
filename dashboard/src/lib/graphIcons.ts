import BookmarkSimpleIcon from "phosphor-svelte/lib/BookmarkSimpleIcon";
import BrainIcon from "phosphor-svelte/lib/BrainIcon";
import ChatIcon from "phosphor-svelte/lib/ChatIcon";
import FolderIcon from "phosphor-svelte/lib/FolderIcon";
import SignpostIcon from "phosphor-svelte/lib/SignpostIcon";
import TagIcon from "phosphor-svelte/lib/TagIcon";
import type { NodeKind } from "./graph";
import { referenceIcons } from "./referenceIcons";

/** The icon for each kind of node, the same as its own pages use where it has one. */
export const graphIcons = {
  project: FolderIcon,
  chat: ChatIcon,
  chapter: BookmarkSimpleIcon,
  topic: TagIcon,
  subject: SignpostIcon,
  ...referenceIcons,
  memory: BrainIcon,
} as const satisfies Record<NodeKind, unknown>;
