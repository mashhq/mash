import FileIcon from "phosphor-svelte/lib/FileIcon";
import GitCommitIcon from "phosphor-svelte/lib/GitCommitIcon";
import GitPullRequestIcon from "phosphor-svelte/lib/GitPullRequestIcon";
import RecordIcon from "phosphor-svelte/lib/RecordIcon";
import type { ReferenceKind } from "./references";

/** The icon for each kind of reference, the same wherever one is shown. */
export const referenceIcons = {
  pull_request: GitPullRequestIcon,
  issue: RecordIcon,
  commit: GitCommitIcon,
  file: FileIcon,
} as const satisfies Record<ReferenceKind, unknown>;
