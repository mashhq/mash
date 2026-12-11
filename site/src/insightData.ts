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
  /** 1 to 5: the `--chart-N` role; 0 is the quiet colour of what is counted together. */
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

/**
 * The agents the charts name, most used first, each with its own colour. The
 * other two are counted together: a chart with six colours reads worse than
 * one with four and a quiet "other".
 */
export const agentSeries: readonly Series[] = [
  { name: "Claude Code", colour: 1 },
  { name: "Codex", colour: 2 },
  { name: "Cursor", colour: 3 },
  { name: "GitHub Copilot", colour: 4 },
  { name: "Other agents", colour: 0 },
];

/** Conversations started each week, one row per week and one figure per series above. */
export const conversations: readonly (readonly number[])[] = [
  [6, 3, 2, 1, 0],
  [7, 4, 3, 1, 1],
  [6, 5, 2, 2, 2],
  [9, 4, 4, 1, 1],
  [8, 7, 3, 2, 3],
  [11, 6, 4, 1, 2],
  [10, 9, 3, 2, 4],
  [13, 8, 5, 3, 3],
  [12, 11, 4, 2, 5],
  [15, 10, 6, 3, 4],
  [14, 13, 5, 2, 6],
  [9, 8, 3, 1, 4],
];

/** The subjects the conversations kept returning to. */
export const themeSeries: readonly Series[] = [
  { name: "Sign-in and tokens", colour: 1 },
  { name: "Checkout tests", colour: 2 },
  { name: "Billing webhooks", colour: 3 },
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
  /** The dates it ran between, as the band says them. */
  readonly dates: string;
  /** What the work of the phase was, for its tooltip. */
  readonly about: string;
  readonly colour: number;
}

/** The phases of the billing API's autumn, which overlap as real work does. */
export const phases: readonly Phase[] = [
  {
    name: "sign-in · tokens",
    from: 0,
    to: 0.3,
    dates: "Sep 7 to Oct 1",
    about: "Moved sign-in to short-lived tokens",
    colour: 1,
  },
  {
    name: "refresh · rotation",
    from: 0.2,
    to: 0.52,
    dates: "Sep 24 to Oct 19",
    about: "Rotated refresh tokens on every use",
    colour: 2,
  },
  {
    name: "webhooks · signing",
    from: 0.44,
    to: 0.76,
    dates: "Oct 12 to Nov 7",
    about: "Signed and verified billing webhooks",
    colour: 3,
  },
  {
    name: "checkout · tests",
    from: 0.6,
    to: 0.88,
    dates: "Oct 26 to Nov 17",
    about: "Covered checkout with end-to-end tests",
    colour: 4,
  },
  {
    name: "mobile · sign-out",
    from: 0.78,
    to: 1,
    dates: "Nov 9 to Nov 25",
    about: "Signed the mobile app out everywhere at once",
    colour: 5,
  },
];

/** Where the project's focus changed, along the same twelve weeks. */
export const changes: readonly number[] = [0.2, 0.44, 0.6, 0.78];

/** The dates named along the timeline's top, and where each falls. */
export const dates = [
  { name: "Sep 7", at: 0 },
  { name: "Oct 1", at: 0.3 },
  { name: "Oct 26", at: 0.61 },
  { name: "Nov 20", at: 0.93 },
] as const;

/** Conversations each day of the twelve weeks, for the strip under the phases. */
export const daily: readonly number[] = Array.from({ length: 80 }, (_, day) => {
  const weekend = day % 7 >= 5;
  const busy = 1.5 + (day / 80) * 4 + ((day * 37) % 11) / 4;
  return weekend ? Math.round(busy / 4) : Math.round(busy);
});

/** A group of chats that belong together: where it lies on the map, from 0 to 1, and how many. */
export interface Cluster {
  readonly name: string;
  readonly x: number;
  readonly y: number;
  readonly chats: number;
  readonly colour: number;
}

export const clusters: readonly Cluster[] = [
  { name: "sign-in · tokens", x: 0.19, y: 0.4, chats: 34, colour: 1 },
  { name: "checkout · tests", x: 0.41, y: 0.66, chats: 27, colour: 2 },
  { name: "billing · webhooks", x: 0.52, y: 0.27, chats: 22, colour: 3 },
  { name: "mobile · release", x: 0.73, y: 0.6, chats: 30, colour: 4 },
  { name: "docs · onboarding", x: 0.86, y: 0.26, chats: 16, colour: 5 },
];

/** Chats that fit no group, which the map leaves quiet between them. */
const ungrouped = 11;

/** One chat on the map: where it is, its group's colour, and the chat it is joined to. */
export interface Point {
  readonly x: number;
  readonly y: number;
  readonly colour: number;
  /** The nearest earlier chat of its group, for the thread drawn between them. */
  readonly to?: { readonly x: number; readonly y: number };
}

/**
 * The map's points: each group's chats scattered about its centre, and the
 * ungrouped ones anywhere. `aspect` is the map's width over its height, so a
 * group stays round on a wide map. The scatter is seeded, so every build
 * draws the same map.
 */
export function mapPoints(aspect: number): Point[] {
  let seed = 20261125;
  const random = () => {
    seed = (seed * 16807) % 2147483647;
    return seed / 2147483647;
  };
  const points: Point[] = [];
  for (const { x, y, chats, colour } of clusters) {
    const spread = 0.045 + chats * 0.0016;
    const group: Point[] = [];
    for (let chat = 0; chat < chats; chat += 1) {
      const far = spread * Math.sqrt(-2 * Math.log(1 - random() * 0.98));
      const turn = random() * 2 * Math.PI;
      const at = { x: x + (far * Math.cos(turn)) / aspect, y: y + far * Math.sin(turn) };
      const near = group.reduce<Point | undefined>((best, other) => {
        const gap = ((other.x - at.x) * aspect) ** 2 + (other.y - at.y) ** 2;
        const least = best ? ((best.x - at.x) * aspect) ** 2 + (best.y - at.y) ** 2 : Infinity;
        return gap < least ? other : best;
      }, undefined);
      group.push({ ...at, colour, to: near && { x: near.x, y: near.y } });
    }
    points.push(...group);
  }
  for (let chat = 0; chat < ungrouped; chat += 1)
    points.push({ x: 0.04 + random() * 0.92, y: 0.08 + random() * 0.84, colour: 0 });
  return points;
}

/** Every chat on the map. */
export const mapped: number = clusters.reduce((count, { chats }) => count + chats, ungrouped);

/** The words of one recurring theme, the weightiest first, each from 0 to 1. */
export const cloud: readonly (readonly [string, number])[] = [
  ["tokens", 1],
  ["refresh", 0.86],
  ["sign-in", 0.8],
  ["session", 0.66],
  ["rotation", 0.6],
  ["cookie", 0.52],
  ["keychain", 0.5],
  ["expiry", 0.44],
  ["logout", 0.4],
  ["scope", 0.34],
  ["secure storage", 0.33],
  ["revoke", 0.3],
  ["audience", 0.24],
  ["leeway", 0.2],
];

export const days = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"] as const;

/** The days in full, as a heatmap cell's tooltip names them. */
export const dayNames = [
  "Monday",
  "Tuesday",
  "Wednesday",
  "Thursday",
  "Friday",
  "Saturday",
  "Sunday",
] as const;

/** Prompts in the busiest hour of the week; the others are its share of them. */
export const peakPrompts = 42;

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

/** An hour of the day as a tooltip says it: "12 AM", "4 PM". */
export function hourName(hour: number): string {
  return `${hour % 12 || 12} ${hour < 12 ? "AM" : "PM"}`;
}

/**
 * A chart tooltip's text, as a mark carries it in `data-tip`: a heading,
 * then a line per series as its colour, name and figure, separated by tabs.
 * src/chartTips.ts draws it.
 */
export function tipText(heading: string, rows: readonly (readonly [Series, number])[]): string {
  return [heading, ...rows.map(([{ colour, name }, value]) => `${colour}\t${name}\t${value}`)].join(
    "\n",
  );
}
