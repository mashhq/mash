// Whether the reader is scrolling down the page right now. On a phone
// Mashy's circle floats in the corner with no column of its own, so it
// tucks toward the screen's edge while the reader scrolls down through what
// it would cover, and comes back as soon as the reader scrolls up, stops, or
// reaches the end. This only reports the scrolling, on the page's root
// element; the stylesheet decides where that matters and what must keep the
// circle in view.
//
// At rest the circle may still sit over something the reader can press, a
// copy button or a small link, and hide much of it. Then, on a phone, it
// tucks the same way until scrolling moves the control clear. A wide row or
// card that loses only a corner keeps the circle where it is.

/** Where the page is scrolled to, and how much of it there is. */
export interface ScrollPlace {
  readonly top: number;
  readonly viewport: number;
  readonly height: number;
}

/** How long the reader rests before the circle comes back, in milliseconds. */
const SETTLE_MS = 700;

/**
 * Whether the reader is going down the page after a scroll from `from` to
 * `to`, given whether they were before. A jump of more than half a screen
 * at once is the page moving itself (a jump to a message, or older messages
 * loading above), not the reader, so it changes nothing.
 */
export function goingDown(was: boolean, from: number, to: ScrollPlace): boolean {
  if (to.top <= 0 || to.top + to.viewport >= to.height - 2) return false;
  const moved = to.top - from;
  if (moved === 0 || Math.abs(moved) > to.viewport / 2) return was;
  return moved > 0;
}

/** What the reader can press or type into. */
const CONTROL = "a[href], button, input, select, textarea, summary, [role='button']";

/** Points across a circle of `size` at (`left`, `top`), inset so its rim's shadow does not count. */
export function circlePoints(left: number, top: number, size: number): [number, number][] {
  const middle = size / 2;
  const reach = size * 0.35;
  return [
    [0, 0],
    [-reach, 0],
    [reach, 0],
    [0, -reach],
    [0, reach],
  ].map(([x, y]) => [left + middle + (x ?? 0), top + middle + (y ?? 0)]);
}

/** A box on the screen. */
export interface Box {
  readonly left: number;
  readonly top: number;
  readonly width: number;
  readonly height: number;
}

/**
 * How much of `control` the circle's box hides, from 0 to 1. A wide row or
 * card loses a corner and can still be pressed beside the circle; a button
 * the size of the circle is hidden.
 */
export function hidden(control: Box, circle: Box): number {
  const across =
    Math.min(control.left + control.width, circle.left + circle.width) -
    Math.max(control.left, circle.left);
  const down =
    Math.min(control.top + control.height, circle.top + circle.height) -
    Math.max(control.top, circle.top);
  const area = control.width * control.height;
  return across > 0 && down > 0 && area > 0 ? (across * down) / area : 0;
}
