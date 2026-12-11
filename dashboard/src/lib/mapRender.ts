import type { Frame, MapCamera } from "./mapCamera";
import type { MapLayout, PlacedLabel } from "./mapLayout";

/** What draws a map's points and group names, through WebGL. */
export interface MapRenderer {
  draw(layout: MapLayout, frame: Frame, camera: MapCamera): Promise<void>;
  /** Follow the camera, naming the groups `placeLabels` found room for. */
  look(camera: MapCamera, frame: Frame, names: readonly PlacedLabel[]): void;
  /** How wide a group's name is drawn at 13 px, as `placeLabels` measures it. */
  measure(text: string): number;
  /** The point drawn nearest a place on the frame, within `reach` px. */
  pointAt(x: number, y: number, reach: number): number | null;
  /** The group whose name is drawn at a place on the frame. */
  groupAt(x: number, y: number): string | null;
  destroy(): void;
}

/** Whether this browser can draw the map at all (deck.gl needs WebGL 2); without it a still picture. */
export function canDrawMap(): boolean {
  try {
    return Boolean(document.createElement("canvas").getContext("webgl2"));
  } catch {
    return false;
  }
}

/** A name no wider than `widest` px, cut with an ellipsis. */
export function fitName(text: string, widest: number, measure: (text: string) => number): string {
  if (measure(text) <= widest) return text;
  let cut = text;
  while (cut.length > 1 && measure(`${cut}…`) > widest) cut = cut.slice(0, -1);
  return `${cut.trimEnd()}…`;
}

/**
 * The flat map's camera in deck.gl's terms. Positions are frame pixels at
 * the whole-map zoom, centred, y up, so the camera's scale is deck.gl's zoom
 * as a power of two. A 3D view would be a second function of this shape
 * (an OrbitView and its view state from its own camera), chosen in
 * `createMapRenderer`; the layers and picking stay as they are.
 */
export function flatViewState(
  camera: MapCamera,
  frame: Frame,
): { target: [number, number, number]; zoom: number } {
  return {
    target: [
      (-camera.x * frame.width) / (2 * camera.scale),
      (-camera.y * frame.height) / (2 * camera.scale),
      0,
    ],
    zoom: Math.log2(camera.scale),
  };
}

/**
 * Start deck.gl on `canvas`. The library is loaded on first use, so a page
 * without a map never downloads it.
 */
export async function createMapRenderer(
  canvas: HTMLCanvasElement,
  host: HTMLElement,
  frame: Frame,
): Promise<MapRenderer> {
  const { startDeck } = await import("./mapDeck");
  return startDeck(canvas, host, frame);
}
