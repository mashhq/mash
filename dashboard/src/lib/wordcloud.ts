import CloudLayout from "d3-cloud";
import { wordcloudPalette } from "../theme/wordcloud";
import { chartPalette } from "./chartView";
import type { ChartSpec, Scalar } from "./insights";
import { fitName } from "./mapRender";
import type { ThemePresentation } from "./themeControls";

/** The most words a cloud holds, as the service bounds it. */
const cloudLimit = 25;

export interface CloudWord {
  readonly text: string;
  readonly weight: number;
  /** The row identity a selection reports. */
  readonly row: number;
  /** A colour of its own: the reader's word colour, the multicolour palette or its series. */
  readonly color: string | null;
}

/**
 * A word cloud's words from its result rows and hint: text from `x`, size
 * from `y`. A theme's presentation gives a word the reader's own colour or a
 * colour from the multicolour palette; otherwise a `color` field colours a
 * word by its series. Rows without text or a positive weight are left out.
 */
export function cloudWords(
  columns: readonly { readonly name: string }[],
  rows: readonly (readonly Scalar[])[],
  hint: ChartSpec,
  presentation: ThemePresentation | null = null,
  rowIds: readonly number[] = [],
): readonly CloudWord[] {
  const names = columns.map((column) => column.name);
  const text = names.indexOf(hint.x);
  const weight = names.indexOf(hint.y ?? "");
  const series = hint.color ? names.indexOf(hint.color) : -1;
  if (text < 0 || weight < 0) return [];
  const own = new Map(presentation?.word_colors.map((word) => [word.term, word.color]) ?? []);
  const domain = [...(hint.color_domain ?? [])];
  const words: CloudWord[] = [];
  for (const [index, row] of rows.slice(0, cloudLimit).entries()) {
    const term = row[text];
    const value = row[weight];
    if (typeof term !== "string" || !term.trim()) continue;
    if (typeof value !== "number" || !Number.isFinite(value) || value <= 0) continue;
    const group = series < 0 ? null : String(row[series] ?? "");
    if (group !== null && !domain.includes(group)) domain.push(group);
    const color =
      own.get(term) ??
      (presentation?.wordcloud_color_mode === "multicolor"
        ? wordcloudPalette[index % wordcloudPalette.length]
        : group === null
          ? null
          : chartPalette[domain.indexOf(group) % chartPalette.length]);
    words.push({ text: term, weight: value, row: rowIds[index] ?? index, color: color ?? null });
  }
  return words;
}

/**
 * Font sizes for a cloud of this size: the largest word as large as the
 * longest label and the total text allow (12 to 48 px), the rest by the
 * square root of their weight down to 10 px.
 */
export function cloudSizes(
  words: readonly CloudWord[],
  width: number,
  height: number,
): (weight: number) => number {
  const longest = Math.max(1, ...words.map((word) => word.text.length));
  const letters = Math.max(
    1,
    words.reduce((sum, word) => sum + word.text.length, 0),
  );
  const largest = Math.max(
    12,
    Math.min(
      48,
      ((width - 20) * 1.3) / longest,
      Math.sqrt((width * height) / (letters * (height < 180 ? 3 : 1.5))),
    ),
  );
  return scaled(words, 10, largest);
}

function scaled(words: readonly CloudWord[], low: number, high: number) {
  const heaviest = Math.max(0, ...words.map((word) => word.weight));
  return (weight: number) =>
    heaviest > 0 ? low + (high - low) * Math.sqrt(Math.max(0, weight) / heaviest) : low;
}

export interface PlacedWord extends CloudWord {
  /** The middle of the word's baseline, in px from the cloud's top left. */
  readonly x: number;
  readonly y: number;
  readonly size: number;
  /** The text as drawn: a listed word may be cut to fit. */
  readonly shown: string;
}

/**
 * Pack every word into the box, largest first, or return null when one does
 * not fit. The same words in the same box are laid out the same way: the
 * places the packing starts from come from a fixed seed.
 */
export function placeWords(
  words: readonly CloudWord[],
  width: number,
  height: number,
  family: string,
  canvas: () => HTMLCanvasElement,
): readonly PlacedWord[] | null {
  const size = cloudSizes(words, width, height);
  const layout = new CloudLayout()
    .size([width, height])
    .overflow(false)
    .random(seeded(1))
    .canvas(canvas);
  const placed = new Map<CloudWord, PlacedWord>();
  for (const word of [...words].sort((a, b) => b.weight - a.weight)) {
    const fontSize = size(word.weight);
    const sprite = layout.getSprite(word.text, {
      font: family,
      fontWeight: 500,
      fontSize,
      // A gap that grows with the word, so large words do not run together.
      padding: Math.max(4, Math.round(fontSize * 0.15)),
    });
    // Every word starts its search from the middle, so the cloud stays centred.
    const at = sprite ? layout.place(sprite, { x: 0, y: 0 }) : null;
    if (!at) return null;
    placed.set(word, {
      ...word,
      x: at.x + width / 2,
      y: at.y + height / 2,
      size: fontSize,
      shown: word.text,
    });
  }
  return words.flatMap((word) => placed.get(word) ?? []);
}

/** What a cloud that could not be packed shows instead: every word, heaviest first. */
export interface CloudList {
  readonly notice: readonly string[];
  readonly words: readonly PlacedWord[];
  readonly height: number;
}

const listRow = 38;

export function listWords(
  words: readonly CloudWord[],
  width: number,
  measure: (text: string, size: number) => number,
): CloudList {
  const notice =
    width < 240
      ? ["Cloud did not fit.", "Weight order.", "Long labels", "shortened."]
      : ["Cloud could not fit every term.", "Weight order with long labels shortened."];
  const top = 16 + notice.length * 15;
  const size = scaled(words, 12, 28);
  const ordered = [...words].sort((a, b) => b.weight - a.weight);
  return {
    notice,
    height: top + ordered.length * listRow,
    words: ordered.map((word, rank) => {
      const fontSize = size(word.weight);
      return {
        ...word,
        shown: fitName(word.text, width - 12, (text) => measure(text, fontSize)),
        x: width / 2,
        y: top + (rank + 0.5) * listRow,
        size: fontSize,
      };
    }),
  };
}

/** Mulberry32: a small seeded generator. */
function seeded(seed: number): () => number {
  let state = seed >>> 0;
  return () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let value = state;
    value = Math.imul(value ^ (value >>> 15), value | 1);
    value ^= value + Math.imul(value ^ (value >>> 7), value | 61);
    return ((value ^ (value >>> 14)) >>> 0) / 4294967296;
  };
}
