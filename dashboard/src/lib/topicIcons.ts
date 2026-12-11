import type { IconComponentProps } from "phosphor-svelte";
import ArchiveIcon from "phosphor-svelte/lib/ArchiveIcon";
import ArrowsClockwiseIcon from "phosphor-svelte/lib/ArrowsClockwiseIcon";
import BellIcon from "phosphor-svelte/lib/BellIcon";
import BookOpenIcon from "phosphor-svelte/lib/BookOpenIcon";
import BroomIcon from "phosphor-svelte/lib/BroomIcon";
import BugIcon from "phosphor-svelte/lib/BugIcon";
import CalendarBlankIcon from "phosphor-svelte/lib/CalendarBlankIcon";
import ChartBarIcon from "phosphor-svelte/lib/ChartBarIcon";
import ChatTextIcon from "phosphor-svelte/lib/ChatTextIcon";
import CheckCircleIcon from "phosphor-svelte/lib/CheckCircleIcon";
import ClockIcon from "phosphor-svelte/lib/ClockIcon";
import CloudArrowUpIcon from "phosphor-svelte/lib/CloudArrowUpIcon";
import CodeIcon from "phosphor-svelte/lib/CodeIcon";
import CreditCardIcon from "phosphor-svelte/lib/CreditCardIcon";
import DatabaseIcon from "phosphor-svelte/lib/DatabaseIcon";
import DeviceMobileIcon from "phosphor-svelte/lib/DeviceMobileIcon";
import DotsThreeCircleIcon from "phosphor-svelte/lib/DotsThreeCircleIcon";
import EnvelopeSimpleIcon from "phosphor-svelte/lib/EnvelopeSimpleIcon";
import FlagIcon from "phosphor-svelte/lib/FlagIcon";
import FunnelIcon from "phosphor-svelte/lib/FunnelIcon";
import GaugeIcon from "phosphor-svelte/lib/GaugeIcon";
import GitBranchIcon from "phosphor-svelte/lib/GitBranchIcon";
import GitCommitIcon from "phosphor-svelte/lib/GitCommitIcon";
import GlobeIcon from "phosphor-svelte/lib/GlobeIcon";
import HandshakeIcon from "phosphor-svelte/lib/HandshakeIcon";
import HardDrivesIcon from "phosphor-svelte/lib/HardDrivesIcon";
import HeartbeatIcon from "phosphor-svelte/lib/HeartbeatIcon";
import HourglassIcon from "phosphor-svelte/lib/HourglassIcon";
import KeyIcon from "phosphor-svelte/lib/KeyIcon";
import LayoutIcon from "phosphor-svelte/lib/LayoutIcon";
import LightningIcon from "phosphor-svelte/lib/LightningIcon";
import ListChecksIcon from "phosphor-svelte/lib/ListChecksIcon";
import LockIcon from "phosphor-svelte/lib/LockIcon";
import MagnifyingGlassIcon from "phosphor-svelte/lib/MagnifyingGlassIcon";
import MoonIcon from "phosphor-svelte/lib/MoonIcon";
import PackageIcon from "phosphor-svelte/lib/PackageIcon";
import PaintBrushIcon from "phosphor-svelte/lib/PaintBrushIcon";
import PencilSimpleIcon from "phosphor-svelte/lib/PencilSimpleIcon";
import PlugsConnectedIcon from "phosphor-svelte/lib/PlugsConnectedIcon";
import QuestionIcon from "phosphor-svelte/lib/QuestionIcon";
import ReceiptIcon from "phosphor-svelte/lib/ReceiptIcon";
import RocketIcon from "phosphor-svelte/lib/RocketIcon";
import ShieldCheckIcon from "phosphor-svelte/lib/ShieldCheckIcon";
import SlidersHorizontalIcon from "phosphor-svelte/lib/SlidersHorizontalIcon";
import TableIcon from "phosphor-svelte/lib/TableIcon";
import TerminalWindowIcon from "phosphor-svelte/lib/TerminalWindowIcon";
import TestTubeIcon from "phosphor-svelte/lib/TestTubeIcon";
import UsersIcon from "phosphor-svelte/lib/UsersIcon";
import WrenchIcon from "phosphor-svelte/lib/WrenchIcon";
import type { Component } from "svelte";
import type { Wire } from "./routes";

// The fixed list of topic icons: what a memory record or an item of Your
// month is about, as a Phosphor glyph drawn on a tile (TopicTile.svelte).
// The names are Mash's (crates/mash-model/src/topic_icons.json, which
// topicIcons.test.ts keeps this equal to); agents and Mashy pick from them,
// so the list only grows.

export type TopicIconName = Wire["TopicIcon"];
type Glyph = Component<IconComponentProps>;

interface TopicIcon {
  readonly glyph: Glyph;
  /** The word for it, such as "Deploy" for the rocket. */
  readonly label: string;
  readonly group: string;
}

export const topicIcons: Readonly<Record<TopicIconName, TopicIcon>> = {
  database: { glyph: DatabaseIcon, label: "Database", group: "Data and storage" },
  "hard-drives": { glyph: HardDrivesIcon, label: "Storage", group: "Data and storage" },
  table: { glyph: TableIcon, label: "Table", group: "Data and storage" },
  "cloud-arrow-up": { glyph: CloudArrowUpIcon, label: "Upload", group: "Data and storage" },
  archive: { glyph: ArchiveIcon, label: "Retention", group: "Data and storage" },
  lock: { glyph: LockIcon, label: "Access", group: "Security" },
  key: { glyph: KeyIcon, label: "Sign-in", group: "Security" },
  "shield-check": { glyph: ShieldCheckIcon, label: "Protection", group: "Security" },
  rocket: { glyph: RocketIcon, label: "Deploy", group: "Deploy and ops" },
  "git-branch": { glyph: GitBranchIcon, label: "Branch", group: "Deploy and ops" },
  "git-commit": { glyph: GitCommitIcon, label: "Commit", group: "Deploy and ops" },
  "terminal-window": { glyph: TerminalWindowIcon, label: "Command line", group: "Deploy and ops" },
  bell: { glyph: BellIcon, label: "Alert", group: "Deploy and ops" },
  flag: { glyph: FlagIcon, label: "Feature flag", group: "Deploy and ops" },
  "arrows-clockwise": {
    glyph: ArrowsClockwiseIcon,
    label: "Job or retry",
    group: "Deploy and ops",
  },
  wrench: { glyph: WrenchIcon, label: "Fix", group: "Deploy and ops" },
  "paint-brush": { glyph: PaintBrushIcon, label: "Style", group: "UI and design" },
  layout: { glyph: LayoutIcon, label: "Layout", group: "UI and design" },
  "device-mobile": { glyph: DeviceMobileIcon, label: "Mobile", group: "UI and design" },
  "chart-bar": { glyph: ChartBarIcon, label: "Chart", group: "UI and design" },
  "sliders-horizontal": { glyph: SlidersHorizontalIcon, label: "Setting", group: "UI and design" },
  "test-tube": { glyph: TestTubeIcon, label: "Test", group: "Testing" },
  bug: { glyph: BugIcon, label: "Bug", group: "Testing" },
  "check-circle": { glyph: CheckCircleIcon, label: "Check", group: "Testing" },
  lightning: { glyph: LightningIcon, label: "Speed", group: "Performance" },
  gauge: { glyph: GaugeIcon, label: "Limit", group: "Performance" },
  heartbeat: { glyph: HeartbeatIcon, label: "Reliability", group: "Performance" },
  "magnifying-glass": { glyph: MagnifyingGlassIcon, label: "Search", group: "Search" },
  funnel: { glyph: FunnelIcon, label: "Filter", group: "Search" },
  "book-open": { glyph: BookOpenIcon, label: "Docs", group: "Docs and writing" },
  "pencil-simple": { glyph: PencilSimpleIcon, label: "Wording", group: "Docs and writing" },
  "chat-text": { glyph: ChatTextIcon, label: "Reply style", group: "Docs and writing" },
  users: { glyph: UsersIcon, label: "People", group: "People and process" },
  handshake: { glyph: HandshakeIcon, label: "Agreement", group: "People and process" },
  "list-checks": { glyph: ListChecksIcon, label: "Plan", group: "People and process" },
  question: { glyph: QuestionIcon, label: "Open question", group: "People and process" },
  "credit-card": { glyph: CreditCardIcon, label: "Payment", group: "Money" },
  receipt: { glyph: ReceiptIcon, label: "Billing", group: "Money" },
  clock: { glyph: ClockIcon, label: "Time of day", group: "Time" },
  "calendar-blank": { glyph: CalendarBlankIcon, label: "Date", group: "Time" },
  hourglass: { glyph: HourglassIcon, label: "Expiry", group: "Time" },
  moon: { glyph: MoonIcon, label: "Late hours", group: "Time" },
  globe: { glyph: GlobeIcon, label: "Web", group: "Misc" },
  "plugs-connected": { glyph: PlugsConnectedIcon, label: "API", group: "Misc" },
  package: { glyph: PackageIcon, label: "Package", group: "Misc" },
  code: { glyph: CodeIcon, label: "Code", group: "Misc" },
  broom: { glyph: BroomIcon, label: "Cleanup", group: "Misc" },
  "envelope-simple": { glyph: EnvelopeSimpleIcon, label: "Email", group: "Misc" },
  "dots-three-circle": { glyph: DotsThreeCircleIcon, label: "Other", group: "Misc" },
};

export const topicIconNames = Object.keys(topicIcons) as readonly TopicIconName[];

/** The icon a name stands for; nothing for a name this build does not know. */
export function topicIcon(name: string | null | undefined): TopicIcon | null {
  return name && Object.hasOwn(topicIcons, name) ? topicIcons[name as TopicIconName] : null;
}

/**
 * What a tile is tinted by. Colour carries identity, never status: a memory
 * by its kind, a topic, area or project by its place in the palette (1 to
 * 8), a fix in the action colour, and everything else neutral.
 */
export type TileTint = "decision" | "preference" | "note" | "neutral" | "fix" | PaletteTint;
export type PaletteTint = 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8;
const PALETTE = 8;

/** The palette tint for the item at `index` of a list, cycling past eight. */
export function paletteTint(index: number): PaletteTint {
  return ((((index % PALETTE) + PALETTE) % PALETTE) + 1) as PaletteTint;
}

/** Each tint's role in the theme, named whole so the theme's checks can find it. */
const tintColors: Readonly<Record<TileTint, string>> = {
  decision: "var(--icon-tint-decision)",
  preference: "var(--icon-tint-preference)",
  note: "var(--icon-tint-note)",
  neutral: "var(--icon-tint-neutral)",
  fix: "var(--icon-tint-fix)",
  1: "var(--icon-tint-1)",
  2: "var(--icon-tint-2)",
  3: "var(--icon-tint-3)",
  4: "var(--icon-tint-4)",
  5: "var(--icon-tint-5)",
  6: "var(--icon-tint-6)",
  7: "var(--icon-tint-7)",
  8: "var(--icon-tint-8)",
};

/** The CSS colour of a tint, for a tile and for a bar that matches it. */
export function tintColor(tint: TileTint): string {
  return tintColors[tint];
}

/** The tile tint of a memory's kind. */
export function kindTint(kind: string): TileTint {
  return kind === "decision" || kind === "preference" ? kind : "note";
}

/** The glyph drawn when a memory has no icon: one for each kind. */
export const kindFallback: Readonly<Record<string, TopicIconName>> = {
  decision: "handshake",
  preference: "sliders-horizontal",
  note: "pencil-simple",
};
