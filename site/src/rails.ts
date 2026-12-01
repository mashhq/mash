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
const DRIFT = 0.03;
/** How long the reader must leave an automatic rail alone before it turns again. */
const IDLE = 2500;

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
  // A card counts as seen when most of it is on screen, in the page and in the rail.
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
    { threshold: 0.6 },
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
 * Makes `track` a ring and turns it slowly, like a conveyor belt; returns
 * what undoes both. The cards are repeated twice before and twice after, and
 * whenever scrolling comes to rest far from the middle set the track is
 * moved back by whole laps, which shows the same cards in the same place: so
 * there is no first or last card to run into, by itself or under a finger.
 * Snapping is off while it turns, and the turn rests while the pointer is
 * over the rail. When the reader scrolls, taps, tabs in or presses a key the
 * turn stops, the rail glides on to the next card and snaps again; once they
 * have left it alone for a few seconds, with no finger down and no focus
 * inside, it turns again from where they left it. It turns whatever the
 * reader's motion setting: the turn is slow, and any touch stops it. While
 * the rail carries `data-hold` it stays still on its first card, which is
 * how a picture of the page is taken.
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
  rail.classList.add("rail-turning");
  track.scrollLeft = home();
  let onScreen = false;
  let resting = false;
  let last = 0;
  let at = track.scrollLeft;
  /** Whether the reader has the rail, and when they last did anything to it. */
  let paused = false;
  let pressed = false;
  let touched = 0;
  const watch = new IntersectionObserver(([entry]) => {
    onScreen = entry?.isIntersecting ?? false;
  });
  watch.observe(rail);
  const turn = (now: number) => {
    // A tab that was hidden comes back with one long gap: do not leap across it.
    const passed = Math.min(now - last, 50);
    if (rail.hasAttribute("data-hold")) {
      // Held, for a picture: still, on its first card.
      at = home();
      if (track.scrollLeft !== at) track.scrollLeft = at;
    } else if (paused) {
      // Left alone for a while, with no finger down and no focus inside, it turns again.
      const idle = !pressed && !resting && !rail.contains(document.activeElement);
      if (idle && now - touched >= IDLE) {
        paused = false;
        at = track.scrollLeft;
        rail.classList.add("rail-turning");
      }
    } else if (last && onScreen && !resting) {
      const round = lap();
      at += passed * DRIFT;
      if (round > 0 && at >= home() + round) at -= round;
      track.scrollLeft = at;
    }
    last = now;
    frame = requestAnimationFrame(turn);
  };
  let frame = requestAnimationFrame(turn);
  // Back to the middle set once scrolling has come to rest, never during it:
  // moving the track under a finger or a fling would stop it dead.
  const centre = () => {
    const round = lap();
    if (round <= 0) return;
    const from = track.scrollLeft - home();
    if (from < -round / 2 || from >= round / 2)
      track.scrollLeft -= Math.round(from / round) * round;
  };
  // The one exception: a burst long enough to come within half a lap of a
  // real end is moved back at once. Stopping a fling beats running out of cards.
  let quiet = 0;
  const ends = "onscrollend" in window;
  const scrolled = () => {
    // While the reader has the rail, its scrolling is theirs: wait for it to end.
    if (paused) touched = performance.now();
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
  const rest = () => {
    resting = true;
  };
  const resume = () => {
    resting = false;
  };
  rail.addEventListener("mouseenter", rest);
  rail.addEventListener("mouseleave", resume);
  const takeOver = ["pointerdown", "wheel", "keydown", "touchstart", "focusin"] as const;
  const letGo = ["pointerup", "pointercancel", "touchend", "touchcancel"] as const;
  let snap = 0;
  const take = (event: Event) => {
    touched = performance.now();
    if (event.type === "pointerdown" || event.type === "touchstart") pressed = true;
    if (paused) return;
    paused = true;
    // Snapping straight away would jerk the rail back to a card. Glide on to
    // the next card's edge first, then let it snap; a finger already dragging
    // simply overrides the glide.
    const next = [...before, ...originals, ...after].find(
      (card) => card.offsetLeft - lead.offsetLeft >= track.scrollLeft - 1,
    );
    if (next) track.scrollTo({ left: next.offsetLeft - lead.offsetLeft, behavior: "smooth" });
    clearTimeout(snap);
    snap = window.setTimeout(() => {
      if (paused) rail.classList.remove("rail-turning");
    }, 500);
  };
  const release = () => {
    pressed = false;
    touched = performance.now();
  };
  for (const name of takeOver) rail.addEventListener(name, take, { passive: true });
  for (const name of letGo) window.addEventListener(name, release, { passive: true });
  const settle = () => {
    cancelAnimationFrame(frame);
    watch.disconnect();
    clearTimeout(snap);
    rail.classList.remove("rail-turning");
    rail.removeEventListener("mouseenter", rest);
    rail.removeEventListener("mouseleave", resume);
    for (const name of takeOver) rail.removeEventListener(name, take);
    for (const name of letGo) window.removeEventListener(name, release);
  };
  return () => {
    settle();
    clearTimeout(quiet);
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
