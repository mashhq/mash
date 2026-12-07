import {
  type MapPoint,
  type MapViewport,
  panViewport,
  pinchViewport,
  wholeMap,
  zoomViewport,
} from "./mapViewport";

export interface MapGestures {
  readonly view: () => MapViewport;
  readonly move: (next: MapViewport) => void;
  /** Where an event is on the map, in shares of its width and height. */
  readonly at: (event: { clientX: number; clientY: number }) => MapPoint;
  readonly size: () => { readonly width: number; readonly height: number } | undefined;
  /** Whether this wheel event zooms; otherwise the page scrolls as usual. */
  readonly wheel: (event: WheelEvent) => boolean;
  readonly enabled: () => boolean;
  /** Told when a press on the map starts (true) and when the last one ends. */
  readonly hold?: (held: boolean) => void;
  /** Every pointer position over the map, before anything else reads it. */
  readonly pointer?: (event: PointerEvent) => void;
}

/** Movement, in px, beyond which a press is a drag and not a click. */
const dragThreshold = 4;

function onOverlay(event: Event): boolean {
  return event.target instanceof Element && event.target.closest("[data-map-ui]") !== null;
}

/**
 * Drag to move, pinch or wheel to zoom, double click to step in. Returns an
 * attachment for the map's element. A drag never ends as a click on the point
 * it finished over, and controls drawn over the map (`data-map-ui`) keep
 * their own gestures.
 */
export function mapGestures(options: MapGestures): (node: HTMLElement) => () => void {
  return (node) => {
    const pointers = new Map<number, MapPoint>();
    // Set when a gesture starts; reading the view here would tie the listeners to it.
    let origin: { view: MapViewport; points: readonly MapPoint[] } = { view: wholeMap, points: [] };
    let dragged = false;
    let suppressClick = false;
    const restart = (): void => {
      origin = { view: options.view(), points: [...pointers.values()] };
    };
    const down = (event: PointerEvent): void => {
      if (!options.enabled() || onOverlay(event)) return;
      if (event.pointerType === "mouse" && event.button !== 0) return;
      if (pointers.size === 0) {
        dragged = false;
        options.hold?.(true);
      }
      pointers.set(event.pointerId, options.at(event));
      restart();
    };
    const move = (event: PointerEvent): void => {
      if (!pointers.has(event.pointerId)) return;
      pointers.set(event.pointerId, options.at(event));
      const [first, second] = [...pointers.values()];
      const [from, other] = origin.points;
      const size = options.size();
      if (!first || !from || !size?.width || !size.height) return;
      if (second && other) {
        dragged = true;
        options.move(
          pinchViewport(origin.view, [from, other], [first, second], size.width / size.height),
        );
        return;
      }
      const dx = first.x - from.x;
      const dy = first.y - from.y;
      if (Math.hypot(dx * size.width, dy * size.height) > dragThreshold) dragged = true;
      if (dragged) options.move(panViewport(origin.view, dx, dy));
    };
    const up = (event: PointerEvent): void => {
      if (!pointers.delete(event.pointerId)) return;
      if (pointers.size > 0) {
        restart();
        return;
      }
      options.hold?.(false);
      if (!dragged) return;
      // The click that ends this drag is dispatched next; later ones are real.
      suppressClick = true;
      setTimeout(() => {
        suppressClick = false;
      }, 0);
    };
    const click = (event: MouseEvent): void => {
      if (!suppressClick || onOverlay(event)) return;
      event.stopPropagation();
      event.preventDefault();
    };
    const wheel = (event: WheelEvent): void => {
      if (!options.enabled() || onOverlay(event) || !options.wheel(event)) return;
      event.preventDefault();
      // A wheel notch reports about 100; a trackpad pinch a few units at a time.
      const delta = Math.max(-60, Math.min(60, event.deltaY));
      options.move(zoomViewport(options.view(), Math.exp(-delta * 0.008), options.at(event)));
    };
    const doubleClick = (event: MouseEvent): void => {
      if (!options.enabled() || onOverlay(event)) return;
      options.move(zoomViewport(options.view(), 2, options.at(event)));
    };
    const track = (event: PointerEvent): void => options.pointer?.(event);
    node.addEventListener("pointerdown", down);
    node.addEventListener("pointerover", track, true);
    node.addEventListener("pointermove", track, true);
    node.addEventListener("click", click, true);
    node.addEventListener("wheel", wheel, { passive: false });
    node.addEventListener("dblclick", doubleClick);
    // A drag continues, and ends, wherever the pointer goes.
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", up);
    return () => {
      node.removeEventListener("pointerdown", down);
      node.removeEventListener("pointerover", track, true);
      node.removeEventListener("pointermove", track, true);
      node.removeEventListener("click", click, true);
      node.removeEventListener("wheel", wheel);
      node.removeEventListener("dblclick", doubleClick);
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", up);
    };
  };
}
