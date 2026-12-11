// What a code field draws behind its text: the colours Shiki gave, but only
// while they are for exactly the text in the field. Colours for an earlier
// text would sit under the wrong characters, so until the new ones arrive the
// field shows its text plain.
import type { Token } from "./highlighter";

/** Lines of coloured runs, with the text they colour. */
export interface Coloured {
  readonly source: string;
  readonly tokens: readonly (readonly Token[])[];
}

/** The coloured lines for `text`, or undefined to draw it plain. */
export function colouredFor(
  coloured: Coloured | undefined,
  text: string,
): readonly (readonly Token[])[] | undefined {
  if (!coloured || coloured.source !== text) return undefined;
  const drawn = coloured.tokens
    .map((line) => line.map((token) => token.content).join(""))
    .join("\n");
  return drawn === text ? coloured.tokens : undefined;
}
