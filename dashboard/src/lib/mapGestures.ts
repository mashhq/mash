export interface MapGestures {
  /** Move the map by a distance in px. */
  readonly pan: (dx: number, dy: number) => void;
  /** Zoom by `factor` about a place in px from the frame's top left. */
  readonly zoom: (factor: number, x: number, y: number) => void;
  /** Whether a plain wheel zooms (a map filling the screen); otherwise only Ctrl or ⌘ and a pinch do. */
  readonly wheelZooms: () => boolean;
  /** Whether one finger moves the map ("Tap to explore"); otherwise it scrolls the page. */
  readonly exploring: () => boolean;
  /** Told when a gesture would have moved the map but scrolls the page instead. */
  readonly hint: (kind: "wheel" | "touch") => void;
  /** Told when a press starts (true) and when the last one ends. */
  readonly hold?: (held: boolean) => void;
}

/** Movement, in px, beyond which a press is a drag and not a tap. */
const dragThreshold = 5;

function onOverlay(event: Event): boolean {
  return event.target instanceof Element && event.target.closest("[data-map-ui]") !== null;
}

/** Safari's own pinch events on a trackpad, which other browsers send as Ctrl + wheel. */
interface GestureEvent extends UIEvent {
  readonly scale: number;
  readonly clientX: number;
  readonly clientY: number;
}

/**
 * The map's gestures, as an attachment for its frame. A mouse drags to move
 * and zooms with Ctrl or ⌘ and the wheel (a trackpad pinch); a plain wheel
 * scrolls the page. On a touchscreen one finger scrolls the page and two
 * move and pinch the map, unless the reader chose to explore, when one
 * finger moves it too. A drag never ends as a tap on the point it finished
 * over, and controls drawn over the map (`data-map-ui`) keep their own
 * gestures.
 */
export function mapGestures(options: MapGestures): (node: HTMLElement) => () => void {
  return (node) => {
    const local = (event: { clientX: number; clientY: number }) => {
      const box = node.getBoundingClientRect();
      return { x: event.clientX - box.left, y: event.clientY - box.top };
    };
    let dragged = false;
    let suppressClick = false;
    const endDrag = (): void => {
      options.hold?.(false);
      if (!dragged) return;
      // The click that ends this drag is dispatched next; later ones are real.
      suppressClick = true;
      setTimeout(() => {
        suppressClick = false;
      }, 0);
    };

    // A mouse or a pen.
    let mouse: { id: number; x: number; y: number; startX: number; startY: number } | null = null;
    const down = (event: PointerEvent): void => {
      if (event.pointerType === "touch" || event.button !== 0 || onOverlay(event)) return;
      mouse = {
        id: event.pointerId,
        x: event.clientX,
        y: event.clientY,
        startX: event.clientX,
        startY: event.clientY,
      };
      dragged = false;
      options.hold?.(true);
    };
    const move = (event: PointerEvent): void => {
      if (!mouse || event.pointerId !== mouse.id) return;
      if (
        !dragged &&
        Math.hypot(event.clientX - mouse.startX, event.clientY - mouse.startY) > dragThreshold
      )
        dragged = true;
      if (dragged) options.pan(event.clientX - mouse.x, event.clientY - mouse.y);
      mouse = { ...mouse, x: event.clientX, y: event.clientY };
    };
    const up = (event: PointerEvent): void => {
      if (!mouse || event.pointerId !== mouse.id) return;
      mouse = null;
      endDrag();
    };
    const wheel = (event: WheelEvent): void => {
      if (onOverlay(event)) return;
      if (!(event.ctrlKey || event.metaKey || options.wheelZooms())) {
        options.hint("wheel");
        return;
      }
      event.preventDefault();
      // A wheel notch reports about 100; a trackpad pinch a few units at a time.
      const delta = Math.max(-60, Math.min(60, event.deltaY * (event.deltaMode === 1 ? 16 : 1)));
      const at = local(event);
      options.zoom(Math.exp(-delta * 0.01), at.x, at.y);
    };
    let gestureScale = 1;
    const gestureStart = (event: Event): void => {
      event.preventDefault();
      gestureScale = 1;
    };
    const gestureChange = (event: Event): void => {
      event.preventDefault();
      const gesture = event as GestureEvent;
      if (!gesture.scale) return;
      const at = local(gesture);
      options.zoom(gesture.scale / gestureScale, at.x, at.y);
      gestureScale = gesture.scale;
    };
    const doubleClick = (event: MouseEvent): void => {
      if (onOverlay(event)) return;
      const at = local(event);
      options.zoom(2, at.x, at.y);
    };
    const click = (event: MouseEvent): void => {
      if (!suppressClick || onOverlay(event)) return;
      event.stopPropagation();
      event.preventDefault();
    };

    // Fingers, by identifier, where each was last seen.
    const fingers = new Map<number, { x: number; y: number }>();
    let travel = 0;
    let hinted = false;
    const middle = () => {
      const points = [...fingers.values()];
      const x = points.reduce((sum, point) => sum + point.x, 0) / points.length;
      const y = points.reduce((sum, point) => sum + point.y, 0) / points.length;
      const [a, b] = points;
      return { x, y, spread: a && b ? Math.hypot(a.x - b.x, a.y - b.y) : 0 };
    };
    // Only the fingers still down: an end the page missed leaves none behind.
    const forget = (event: TouchEvent): void => {
      const down = new Set([...event.touches].map((touch) => touch.identifier));
      for (const id of fingers.keys()) if (!down.has(id)) fingers.delete(id);
    };
    const touchStart = (event: TouchEvent): void => {
      forget(event);
      if (onOverlay(event)) return;
      if (fingers.size === 0) {
        travel = 0;
        dragged = false;
        hinted = false;
        options.hold?.(true);
      }
      for (const touch of event.changedTouches) fingers.set(touch.identifier, local(touch));
    };
    const touchMove = (event: TouchEvent): void => {
      if (fingers.size === 0) return;
      if (fingers.size < 2 && !options.exploring()) {
        const [finger] = fingers.values();
        const [touch] = event.changedTouches;
        if (!finger || !touch || hinted) return;
        const now = local(touch);
        // A sideways drag looks like an attempt to move the map.
        const across = Math.abs(now.x - finger.x);
        if (across > 24 && across > Math.abs(now.y - finger.y)) {
          hinted = true;
          options.hint("touch");
        }
        return;
      }
      if (event.cancelable) event.preventDefault();
      const before = middle();
      for (const touch of event.changedTouches)
        if (fingers.has(touch.identifier)) fingers.set(touch.identifier, local(touch));
      const after = middle();
      if (before.spread > 0 && after.spread > 0)
        options.zoom(after.spread / before.spread, before.x, before.y);
      options.pan(after.x - before.x, after.y - before.y);
      travel +=
        Math.hypot(after.x - before.x, after.y - before.y) + Math.abs(after.spread - before.spread);
      if (travel > dragThreshold) dragged = true;
    };
    const touchEnd = (event: TouchEvent): void => {
      const had = fingers.size;
      forget(event);
      if (had > 0 && fingers.size === 0) endDrag();
    };

    node.addEventListener("pointerdown", down);
    node.addEventListener("click", click, true);
    node.addEventListener("dblclick", doubleClick);
    node.addEventListener("wheel", wheel, { passive: false });
    node.addEventListener("gesturestart", gestureStart);
    node.addEventListener("gesturechange", gestureChange);
    node.addEventListener("touchstart", touchStart, { passive: true });
    node.addEventListener("touchmove", touchMove, { passive: false });
    node.addEventListener("touchend", touchEnd);
    node.addEventListener("touchcancel", touchEnd);
    // A drag continues, and ends, wherever the pointer goes.
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", up);
    return () => {
      node.removeEventListener("pointerdown", down);
      node.removeEventListener("click", click, true);
      node.removeEventListener("dblclick", doubleClick);
      node.removeEventListener("wheel", wheel);
      node.removeEventListener("gesturestart", gestureStart);
      node.removeEventListener("gesturechange", gestureChange);
      node.removeEventListener("touchstart", touchStart);
      node.removeEventListener("touchmove", touchMove);
      node.removeEventListener("touchend", touchEnd);
      node.removeEventListener("touchcancel", touchEnd);
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", up);
    };
  };
}
