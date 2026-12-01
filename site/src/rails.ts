/**
 * The card rails' behaviour.
 *
 * A rail is a plain scroll container that snaps to its cards, so it works
 * without this script. The script shows the previous and next buttons, which
 * move one card and switch off at either end, makes the arrow keys move one
 * card while the rail has the focus, and marks each card `seen` once it has
 * come into view, so its picture can play in (the rail is marked `rail-live`
 * first; without the script nothing is hidden). A rail marked
 * `data-rail-auto` is a ring: it has no first or last card, and it turns
 * slowly by itself while it is on screen, pausing while the reader has it.
 */

/** How fast an automatic rail turns, in pixels a millisecond. */
const DRIFT = 0.07;
/** How long the reader must leave an automatic rail alone before it turns again. */
const IDLE = 200;

type Stop = () => void;

/** Starts one rail; returns what stops it and shows every card again. */
function mountRail(rail: HTMLElement): Stop {
  const track = rail.querySelector<HTMLElement>("[data-rail-track]");
  const go = rail.querySelector<HTMLElement>("[data-rail-go]");
  if (!track || !go) return () => {};
  const buttons = [...go.querySelectorAll<HTMLButtonElement>("button")];
  /** One card and the gap after it, in pixels. */
  const step = () => {
    const [first, second] = track.children;
    if (!(first instanceof HTMLElement)) return track.clientWidth;
    return second instanceof HTMLElement ? second.offsetLeft - first.offsetLeft : first.offsetWidth;
  };
  const move = (by: number) => track.scrollBy({ left: by * step(), behavior: "smooth" });
  const refresh = () => {
    const end = track.scrollWidth - track.clientWidth;
    for (const button of buttons)
      button.disabled =
        button.dataset.step === "-1" ? track.scrollLeft <= 1 : track.scrollLeft >= end - 1;
  };
  const onClick = (event: MouseEvent) => {
    const button = (event.target as Element).closest<HTMLButtonElement>("button[data-step]");
    if (button) move(Number(button.dataset.step));
  };
  const onKey = (event: KeyboardEvent) => {
    if (event.target !== track || (event.key !== "ArrowRight" && event.key !== "ArrowLeft")) return;
    event.preventDefault();
    move(event.key === "ArrowRight" ? 1 : -1);
  };
  // A card counts as seen once a third of it is on screen, in the page and in the rail.
  const cards = [...track.children].filter(
    (card): card is HTMLElement => card instanceof HTMLElement,
  );
  const seen = new IntersectionObserver(
    (entries) => {
      for (const entry of entries)
        if (entry.isIntersecting) {
          entry.target.classList.add("seen");
          seen.unobserve(entry.target);
        }
    },
    { threshold: 0.3 },
  );
  for (const card of cards) seen.observe(card);
  rail.classList.add("rail-live");
  go.hidden = false;
  go.addEventListener("click", onClick);
  track.addEventListener("keydown", onKey);
  track.addEventListener("scroll", refresh, { passive: true });
  const sized = new ResizeObserver(refresh);
  sized.observe(track);
  refresh();
  const auto = rail.hasAttribute("data-rail-auto") ? autoplay(rail, track) : () => {};
  return () => {
    auto();
    rail.classList.remove("rail-live");
    for (const card of cards) card.classList.remove("seen");
    seen.disconnect();
    go.hidden = true;
    go.removeEventListener("click", onClick);
    track.removeEventListener("keydown", onKey);
    track.removeEventListener("scroll", refresh);
    sized.disconnect();
  };
}

/**
 * Makes `track` a ring and turns it like a conveyor belt; returns what
 * undoes both. The cards are repeated twice before and twice after, and
 * whenever scrolling comes to rest far from the middle set the track is
 * moved back by whole laps, which shows the same cards in the same place: so
 * there is no first or last card to run into, by itself or under a finger.
 *
 * The turn is a stylesheet animation that slides every card one lap and
 * starts over, which the browser draws without this script, so it stays
 * smooth; the rail's scroll position does not change while it turns. The
 * turn rests while a mouse is over the rail or the rail is off screen.
 * When the reader scrolls, taps, tabs in or presses a key, the distance the
 * belt has slid becomes scroll position in the same frame, so nothing moves,
 * the rail glides on to the next card and snaps again; once they have left
 * it alone for a moment, with no finger down and no keyboard focus inside, it
 * turns again from where they left it. It turns whatever the reader's motion
 * setting: any touch stops it. While the rail carries `data-hold` it stays
 * still on its first card, which is how a picture of the page is taken.
 */
function autoplay(rail: HTMLElement, track: HTMLElement): Stop {
  const originals = [...track.children].filter(
    (card): card is HTMLElement => card instanceof HTMLElement,
  );
  const [first] = originals;
  if (!first) return () => {};
  const repeat = () =>
    originals.map((card) => {
      const copy = card.cloneNode(true) as HTMLElement;
      copy.setAttribute("aria-hidden", "true");
      copy.classList.add("seen");
      return copy;
    });
  // Two laps of room each way: more than one burst of swipes or taps covers.
  const before = [...repeat(), ...repeat()];
  const after = [...repeat(), ...repeat()];
  track.prepend(...before);
  track.append(...after);
  const lead = before[0] ?? first;
  /** One time round, in pixels: from a card to its repeat. */
  const lap = () => (first.offsetLeft - lead.offsetLeft) / 2;
  /** Where the middle set begins. */
  const home = () => first.offsetLeft - lead.offsetLeft;
  /** Tells the stylesheet how far a lap is and how long it takes. */
  const measure = () => {
    const round = lap();
    rail.style.setProperty("--rail-lap", `${round}px`);
    rail.style.setProperty("--rail-lap-time", `${Math.round(round / DRIFT)}ms`);
  };
  /** How far the belt has slid since it last started, in pixels. */
  const slid = () => -new DOMMatrixReadOnly(getComputedStyle(first).transform).m41;
  // Back to the middle set once scrolling has come to rest, never during it:
  // moving the track under a finger or a fling would stop it dead.
  const centre = () => {
    const round = lap();
    if (round <= 0) return;
    const from = track.scrollLeft - home();
    if (from < -round / 2 || from >= round / 2)
      track.scrollLeft -= Math.round(from / round) * round;
  };
  /** Whether the reader has the rail, and when they last did anything to it. */
  let paused = false;
  let pressed = false;
  let hovered = false;
  let onScreen = false;
  let touched = 0;
  let snap = 0;
  const held = () => rail.hasAttribute("data-hold");
  const go = () => {
    paused = false;
    clearTimeout(snap);
    rail.classList.add("rail-loose", "rail-turning");
  };
  /** Stops the belt where it is: what it slid becomes scroll position, so nothing moves. */
  const halt = () => {
    const by = rail.classList.contains("rail-turning") ? slid() : 0;
    rail.classList.remove("rail-turning");
    track.scrollLeft += by;
    centre();
  };
  const rest = () => rail.classList.toggle("rail-resting", hovered || !onScreen);
  measure();
  rail.classList.add("rail-loose");
  track.scrollLeft = home();
  if (!held()) go();
  const watch = new IntersectionObserver(([entry]) => {
    onScreen = entry?.isIntersecting ?? false;
    rest();
  });
  watch.observe(rail);
  rest();
  const sized = new ResizeObserver(measure);
  sized.observe(track);
  // Held, for a picture: still, on its first card.
  const holds = new MutationObserver(() => {
    if (!held()) return;
    halt();
    paused = true;
    touched = Number.POSITIVE_INFINITY;
    track.scrollLeft = home();
  });
  holds.observe(rail, { attributes: true, attributeFilter: ["data-hold"] });
  // The one exception to waiting for rest: a burst long enough to come within
  // half a lap of a real end is moved back at once. Stopping a fling beats
  // running out of cards.
  let quiet = 0;
  const ends = "onscrollend" in window;
  const scrolled = () => {
    // While the reader has the rail, its scrolling is theirs: wait for it to end.
    if (paused) touched = Math.max(touched, performance.now());
    const round = lap();
    const room = Math.min(
      track.scrollLeft,
      track.scrollWidth - track.clientWidth - track.scrollLeft,
    );
    if (round > 0 && room < round / 2) centre();
    if (ends) return;
    clearTimeout(quiet);
    quiet = window.setTimeout(centre, 140);
  };
  track.addEventListener("scroll", scrolled, { passive: true });
  if (ends) track.addEventListener("scrollend", centre, { passive: true });
  // Only a mouse hovers. A finger's tap also reports a pointer coming in, and
  // on a phone nothing reports it leaving, which would rest the turn for good.
  const enter = (event: PointerEvent) => {
    if (event.pointerType !== "mouse") return;
    hovered = true;
    rest();
  };
  const leave = () => {
    hovered = false;
    rest();
  };
  // Over the cards only: the pointer on the arrows under them must not hold
  // the rail still after a click.
  track.addEventListener("pointerenter", enter);
  track.addEventListener("pointerleave", leave);
  const takeOver = ["pointerdown", "wheel", "keydown", "touchstart", "focusin"] as const;
  const letGo = ["pointerup", "pointercancel", "touchend", "touchcancel"] as const;
  const take = (event: Event) => {
    if (held()) return;
    touched = performance.now();
    if (event.type === "pointerdown" || event.type === "touchstart") pressed = true;
    if (paused) return;
    paused = true;
    halt();
    // Snapping straight away would jerk the rail back to a card. Glide on to
    // the next card's edge first, then let it snap; a finger already dragging
    // simply overrides the glide.
    const next = [...before, ...originals, ...after].find(
      (card) => card.offsetLeft - lead.offsetLeft >= track.scrollLeft - 1,
    );
    if (next) track.scrollTo({ left: next.offsetLeft - lead.offsetLeft, behavior: "smooth" });
    clearTimeout(snap);
    snap = window.setTimeout(() => {
      if (paused) rail.classList.remove("rail-loose");
    }, 500);
  };
  const release = () => {
    pressed = false;
    if (Number.isFinite(touched)) touched = performance.now();
  };
  for (const name of takeOver) rail.addEventListener(name, take, { passive: true });
  for (const name of letGo) window.addEventListener(name, release, { passive: true });
  // Left alone for a while, with no finger down and no focus inside, it turns again.
  const again = window.setInterval(() => {
    // Focus counts only when the keyboard put it there: a tap focuses the
    // rail too, and that must not keep it still.
    const idle = !pressed && !hovered && !rail.querySelector(":focus-visible");
    if (paused && idle && performance.now() - touched >= IDLE) go();
  }, 250);
  return () => {
    halt();
    clearInterval(again);
    clearTimeout(snap);
    clearTimeout(quiet);
    watch.disconnect();
    sized.disconnect();
    holds.disconnect();
    rail.classList.remove("rail-loose", "rail-resting");
    rail.style.removeProperty("--rail-lap");
    rail.style.removeProperty("--rail-lap-time");
    track.removeEventListener("pointerenter", enter);
    track.removeEventListener("pointerleave", leave);
    for (const name of takeOver) rail.removeEventListener(name, take);
    for (const name of letGo) window.removeEventListener(name, release);
    track.removeEventListener("scroll", scrolled);
    track.removeEventListener("scrollend", centre);
    const start = home();
    for (const copy of [...before, ...after]) copy.remove();
    track.scrollLeft -= start;
  };
}

/** Starts every rail in `root`; returns what stops them. */
export function mountRails(root: HTMLElement): Stop {
  const stops = [...root.querySelectorAll<HTMLElement>("[data-rail]")].map(mountRail);
  return () => {
    for (const stop of stops) stop();
  };
}
