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

/** Reports scrolling down as `data-scrolling="down"` on `root` until stopped. */
export function watchScrolling(root: HTMLElement = document.documentElement): () => void {
  let last = window.scrollY;
  let down = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const show = (next: boolean): void => {
    down = next;
    if (next) root.dataset.scrolling = "down";
    else delete root.dataset.scrolling;
  };
  const scrolled = (): void => {
    const place = { top: window.scrollY, viewport: window.innerHeight, height: root.scrollHeight };
    show(goingDown(down, last, place));
    last = place.top;
    clearTimeout(timer);
    if (down) timer = setTimeout(() => show(false), SETTLE_MS);
  };
  window.addEventListener("scroll", scrolled, { passive: true });
  return () => {
    window.removeEventListener("scroll", scrolled);
    clearTimeout(timer);
    show(false);
  };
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

/** Hiding more than this share of a control puts the circle in its way. */
const IN_THE_WAY = 0.25;

/** Whether the circle, where it rests, hides much of a control the reader can press. */
function covering(circle: HTMLElement): boolean {
  const style = getComputedStyle(circle);
  const size = circle.offsetWidth;
  // Where the circle rests, untucked: its offsets ignore translate and scale.
  const left = window.innerWidth - Number.parseFloat(style.right) - size;
  const top = window.innerHeight - Number.parseFloat(style.bottom) - size;
  const resting = { left, top, width: size, height: size };
  const controls = new Set<Element>();
  for (const [x, y] of circlePoints(left, top, size))
    for (const element of document.elementsFromPoint(x, y)) {
      const control = circle.contains(element) ? null : element.closest(CONTROL);
      if (control) controls.add(control);
    }
  return [...controls].some(
    (control) =>
      // A control drawn only on hover or focus, such as a message's copy
      // link on a wide screen, is not in the way until it shows.
      control.checkVisibility({ opacityProperty: true, visibilityProperty: true }) &&
      hidden(control.getBoundingClientRect(), resting) > IN_THE_WAY,
  );
}

/**
 * Reports `data-covering` on `root` while the circle rests over a control,
 * hiding much of it, checked as the page scrolls, resizes or grows, and as
 * its fonts and pictures arrive, which move what lies under the circle.
 * `data-covering-checked` is on `root` while that answer is current, and off
 * from a change until the check that follows it has run, so a test can wait
 * for the decision before taking a picture.
 */
export function watchCovering(
  circle: HTMLElement,
  root: HTMLElement = document.documentElement,
): () => void {
  let frame = 0;
  const check = (): void => {
    frame = 0;
    if (covering(circle)) root.dataset.covering = "";
    else delete root.dataset.covering;
    root.dataset.coveringChecked = "";
  };
  const soon = (): void => {
    delete root.dataset.coveringChecked;
    if (!frame) frame = requestAnimationFrame(check);
  };
  const grown = new ResizeObserver(soon);
  grown.observe(document.body);
  window.addEventListener("scroll", soon, { passive: true });
  window.addEventListener("resize", soon);
  // A picture's load does not bubble; the capture phase still sees it.
  document.addEventListener("load", soon, { capture: true, passive: true });
  document.fonts.addEventListener("loadingdone", soon);
  soon();
  return () => {
    grown.disconnect();
    window.removeEventListener("scroll", soon);
    window.removeEventListener("resize", soon);
    document.removeEventListener("load", soon, { capture: true });
    document.fonts.removeEventListener("loadingdone", soon);
    cancelAnimationFrame(frame);
    delete root.dataset.covering;
    delete root.dataset.coveringChecked;
  };
}
