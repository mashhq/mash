import { Deck, OrthographicView } from "@deck.gl/core";
import { ScatterplotLayer, TextLayer } from "@deck.gl/layers";
import { type Frame, type MapCamera, pointGrowth } from "./mapCamera";
import { mapColorCount, type PlacedLabel } from "./mapLayout";
import { fitName, flatViewState, type MapRenderer } from "./mapRender";

// Loaded only when a map opens (`createMapRenderer`), with deck.gl.

type Rgba = [number, number, number, number];

/** A theme role as an RGBA colour, read the way the page draws it. */
function roleColor(host: HTMLElement, name: string): Rgba {
  const canvas = document.createElement("canvas");
  canvas.width = 1;
  canvas.height = 1;
  const context = canvas.getContext("2d", { willReadFrequently: true });
  if (!context) return [128, 128, 128, 255];
  context.fillStyle = getComputedStyle(host).getPropertyValue(name).trim();
  context.fillRect(0, 0, 1, 1);
  const [r = 128, g = 128, b = 128, a = 255] = context.getImageData(0, 0, 1, 1).data;
  return [r, g, b, a];
}

type Name = { placed: PlacedLabel; text: string; position: [number, number] };
type Points = {
  length: number;
  attributes: Record<
    string,
    { value: Float32Array | Uint8Array; size: number; normalized?: boolean }
  >;
};

/**
 * Draw a map with deck.gl on `canvas`. deck.gl only draws and picks: the map's
 * own gestures move its camera (`look`), and it never sees a pointer itself.
 */
export async function startDeck(
  canvas: HTMLCanvasElement,
  host: HTMLElement,
  frame: Frame,
): Promise<MapRenderer> {
  const groupColors = Array.from({ length: mapColorCount }, (_, index) =>
    roleColor(host, `--chart-${index + 1}`),
  );
  const faint = roleColor(host, "--text-faint");
  const palette: Rgba[] = [
    ...groupColors.map(([r, g, b]): Rgba => [r, g, b, 235]),
    [faint[0], faint[1], faint[2], 180],
  ];
  const well = roleColor(host, "--surface-well");
  const fontFamily = getComputedStyle(host).getPropertyValue("--type-sans").trim() || "sans-serif";
  // The names' face loads only once something asks for it; the atlas is drawn from it once.
  await document.fonts?.load(`600 13px ${fontFamily}`).catch(() => []);
  const measurer = document.createElement("canvas").getContext("2d");
  if (measurer) measurer.font = `600 13px ${fontFamily}`;
  // Each letter's own width, as deck.gl lays a name out (without kerning).
  const widths = new Map<string, number>();
  const measure = (text: string): number => {
    let width = 0;
    for (const letter of text) {
      let known = widths.get(letter);
      if (known === undefined) {
        known = measurer?.measureText(letter).width ?? 7;
        widths.set(letter, known);
      }
      width += known;
    }
    return width;
  };

  let current = frame;
  let camera: MapCamera = { scale: 1, x: 0, y: 0 };
  let points: Points = { length: 0, attributes: {} };
  let rows: readonly number[] = [];
  let names: Name[] = [];
  let texts = new Map<string, string>();

  function layers() {
    return [
      new ScatterplotLayer({
        id: "points",
        data: points as never,
        radiusUnits: "pixels",
        radiusScale: pointGrowth(camera),
        stroked: false,
        antialiasing: true,
        pickable: true,
      }),
      // No names yet would build an empty glyph atlas, which WebGL warns about.
      names.length > 0 &&
        new TextLayer<Name>({
          id: "labels",
          data: names,
          getPosition: (name) => name.position,
          getText: (name) => name.text,
          getColor: (name) => {
            const color = name.placed.label.color;
            const [r, g, b] = color === null ? faint : (groupColors[color] ?? faint);
            return [r, g, b, 255];
          },
          getSize: (name) => (name.placed.small ? 11 : 13),
          sizeUnits: "pixels",
          fontFamily,
          fontWeight: 600,
          characterSet: "auto",
          fontSettings: { sdf: true, fontSize: 48, buffer: 6, radius: 12 },
          // In font-atlas px (48 px glyphs): about a pixel of the ground around each letter.
          outlineWidth: 4,
          outlineColor: [well[0], well[1], well[2], 230],
          // A soft pad of the map's own ground, so a name reads over its group's points.
          background: true,
          getBackgroundColor: [well[0], well[1], well[2], 175],
          backgroundPadding: [4, 1],
          backgroundBorderRadius: 4,
          getTextAnchor: "middle",
          getAlignmentBaseline: "center",
          pickable: true,
        }),
    ];
  }

  const deck = await new Promise<Deck<OrthographicView>>((resolve, reject) => {
    const made: Deck<OrthographicView> = new Deck<OrthographicView>({
      canvas,
      width: "100%",
      height: "100%",
      views: new OrthographicView({ id: "map", flipY: false }),
      viewState: flatViewState(camera, current),
      controller: false,
      useDevicePixels: true,
      // CSS size times the device pixel ratio, as an emulated phone or zoomed page reports it.
      deviceProps: { createCanvasContext: { pixelSizeSource: "css-dpr" } },
      onLoad: () => resolve(made),
      onError: (error) => reject(error),
    });
  });
  const show = () => deck.setProps({ viewState: flatViewState(camera, current), layers: layers() });

  return {
    async draw(layout, next, view) {
      current = next;
      camera = view;
      const half = { x: next.width / 2, y: next.height / 2 };
      const count = layout.rows.length;
      const position = new Float32Array(count * 2);
      const color = new Uint8Array(count * 4);
      const radius = new Float32Array(count);
      const neutral = palette[mapColorCount] ?? [0, 0, 0, 0];
      for (let index = 0; index < count; index += 1) {
        position[index * 2] = (layout.u[index] ?? 0) * half.x;
        position[index * 2 + 1] = (layout.v[index] ?? 0) * half.y;
        color.set(palette[layout.color[index] ?? mapColorCount] ?? neutral, index * 4);
        radius[index] = (layout.sizes[layout.size[index] ?? 0] ?? 4) / 2;
      }
      points = {
        length: count,
        attributes: {
          getPosition: { value: position, size: 2 },
          getFillColor: { value: color, size: 4, normalized: true },
          getRadius: { value: radius, size: 1 },
        },
      };
      rows = layout.rows;
      const widest = Math.min(200, next.width * 0.42);
      texts = new Map(
        layout.labels.map((label) => [label.group, fitName(label.text, widest, measure)]),
      );
      show();
    },
    look(view, next, placed) {
      camera = view;
      current = next;
      const half = { x: next.width / 2, y: next.height / 2 };
      names = placed.map((name) => ({
        placed: name,
        text: texts.get(name.label.group) ?? name.label.text,
        position: [name.label.u * half.x, name.label.v * half.y],
      }));
      show();
    },
    measure,
    pointAt(x, y, reach) {
      const found = deck.pickObject({ x, y, radius: reach, layerIds: ["points"] });
      return found && found.index >= 0 && found.index < rows.length ? found.index : null;
    },
    groupAt(x, y) {
      const found = deck.pickObject({ x, y, radius: 2, layerIds: ["labels"] });
      return (found?.object as Name | undefined)?.placed.label.group ?? null;
    },
    destroy() {
      deck.finalize();
    },
  };
}
