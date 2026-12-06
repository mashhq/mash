/**
 * The made-up history behind the landing page's Insights charts: twelve weeks
 * of conversations with six agents, the subjects they were about, one
 * project's phases, and the hours they happened in. Every figure is invented,
 * like the rest of the page's history; the charts (InsightChart.astro) and the
 * hero's window (HeroShot.astro) read the same numbers so they agree.
 */

/** One series of a chart: its name and which of the theme's chart colours draws it. */
export interface Series {
  readonly name: string;
  /** 1 to 6: the `--chart-N` role. */
  readonly colour: number;
}

/** The Mondays the weeks begin on, the last one still under way. */
export const weeks = [
  "Sep 7",
  "Sep 14",
  "Sep 21",
  "Sep 28",
  "Oct 5",
  "Oct 12",
  "Oct 19",
  "Oct 26",
  "Nov 2",
  "Nov 9",
  "Nov 16",
  "Nov 23",
] as const;

/** The agents in the dashboard's order, which is alphabetical, with its colours. */
export const agentSeries: readonly Series[] = [
  { name: "Antigravity", colour: 1 },
  { name: "Claude Code", colour: 2 },
  { name: "Codex", colour: 3 },
  { name: "GitHub Copilot", colour: 4 },
  { name: "Cursor", colour: 5 },
  { name: "OpenCode", colour: 6 },
];

/** Conversations started each week, one row per week and one figure per agent. */
export const conversations: readonly (readonly number[])[] = [
  [0, 6, 3, 1, 2, 0],
  [0, 7, 4, 1, 3, 1],
  [1, 6, 5, 2, 2, 1],
  [0, 9, 4, 1, 4, 1],
  [1, 8, 7, 2, 3, 2],
  [1, 11, 6, 1, 4, 1],
  [2, 10, 9, 2, 3, 2],
  [1, 13, 8, 3, 5, 2],
  [2, 12, 11, 2, 4, 3],
  [2, 15, 10, 3, 6, 2],
  [3, 14, 13, 2, 5, 3],
  [2, 9, 8, 1, 3, 2],
];

/** The subjects the conversations kept returning to. */
export const themeSeries: readonly Series[] = [
  { name: "Sign-in and tokens", colour: 2 },
  { name: "Checkout tests", colour: 3 },
  { name: "Billing webhooks", colour: 1 },
  { name: "Mobile release", colour: 4 },
  { name: "Docs", colour: 5 },
];

/** Turns about each subject each week, one row per week. */
export const themes: readonly (readonly number[])[] = [
  [14, 2, 0, 1, 3],
  [18, 3, 1, 1, 2],
  [16, 4, 2, 2, 4],
  [12, 9, 3, 2, 3],
  [9, 14, 6, 3, 2],
  [7, 12, 11, 4, 4],
  [6, 8, 16, 6, 3],
  [8, 6, 18, 9, 5],
  [11, 9, 13, 14, 4],
  [9, 13, 8, 19, 6],
  [7, 10, 6, 22, 8],
  [5, 6, 4, 15, 5],
];

/** A phase of work on one project: when it ran, as fractions of the twelve weeks. */
export interface Phase {
  readonly name: string;
  readonly from: number;
  readonly to: number;
  readonly chats: number;
  readonly colour: number;
}

/** The phases of the billing API's autumn, which overlap as real work does. */
export const phases: readonly Phase[] = [
  { name: "Token design", from: 0, to: 0.27, chats: 14, colour: 2 },
  { name: "Refresh rotation", from: 0.17, to: 0.52, chats: 21, colour: 3 },
  { name: "Webhook signing", from: 0.42, to: 0.76, chats: 17, colour: 1 },
  { name: "Checkout flake hunt", from: 0.6, to: 0.86, chats: 12, colour: 5 },
  { name: "Mobile sign-out", from: 0.75, to: 0.96, chats: 9, colour: 4 },
];

/** The months the twelve weeks cross, and where each begins along them. */
export const months = [
  { name: "Sep", at: 0 },
  { name: "Oct", at: 0.29 },
  { name: "Nov", at: 0.66 },
] as const;

export const days = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"] as const;

/**
 * How busy each hour of each day was, from 0 to 1: a working day that peaks
 * after lunch, a quieter weekend, and a little late at night. The wobble is
 * fixed, so the picture is the same on every build.
 */
export const hours: readonly (readonly number[])[] = days.map((_, day) =>
  Array.from({ length: 24 }, (_, hour) => {
    const working = Math.exp(-((hour - 14) ** 2) / 26) * (day < 5 ? 1 : 0.3);
    const late = hour >= 21 ? 0.22 : 0;
    const wobble = 0.72 + (((day * 7 + hour * 13) % 10) / 10) * 0.5;
    return Math.round(Math.min(1, (working + late) * wobble) * 100) / 100;
  }),
);

const sum = (values: readonly number[]): number =>
  values.reduce((total, value) => total + value, 0);

/** Conversations with each agent over the twelve weeks. */
export const byAgent: readonly number[] = agentSeries.map((_, agent) =>
  sum(conversations.map((week) => week[agent] ?? 0)),
);

/** Every conversation of the twelve weeks. */
export const total: number = sum(byAgent);

/** The top of a chart's value axis: the largest stack, rounded up to a whole step. */
export function ceiling(rows: readonly (readonly number[])[], step: number): number {
  return Math.ceil(Math.max(...rows.map(sum)) / step) * step;
}
