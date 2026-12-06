/**
 * The Insights band's one behaviour: the window turns to the next chart by
 * itself every few seconds, so a reader who only looks still sees them all.
 *
 * The chart names are radio buttons and the stylesheet shows the chart whose
 * button is checked, so choosing works without this script. The turning runs
 * only while the window is on screen and not pointed at or focused, and never
 * for a reader who prefers less motion. A choice by the reader stops it for
 * good. While the window carries a `data-hold` attribute its turn comes and
 * goes with nothing changed, which is how a picture is taken of it.
 */

/** How long each chart stays before the next shows by itself. */
const stayMs = 5000;

/** Starts the turning in `root`; returns what stops it and shows the first chart again. */
export function mountInsights(root: HTMLElement): () => void {
  const tabs = [...root.querySelectorAll<HTMLInputElement>('input[type="radio"]')];
  if (tabs.length < 2 || matchMedia("(prefers-reduced-motion: reduce)").matches) return () => {};
  let timer: number | undefined;
  let chosen = false;
  let seen = false;
  let held = false;

  const schedule = () => {
    clearTimeout(timer);
    timer = undefined;
    if (chosen || !seen || held || document.hidden) return;
    timer = window.setTimeout(() => {
      if (!root.hasAttribute("data-hold")) {
        const next = tabs[(tabs.findIndex((tab) => tab.checked) + 1) % tabs.length];
        // Setting the property sends no change event, so only the reader's own choice does.
        if (next) next.checked = true;
      }
      schedule();
    }, stayMs);
  };
  const choose = () => {
    chosen = true;
    schedule();
  };
  const hold = () => {
    held = true;
    schedule();
  };
  const release = () => {
    held = false;
    schedule();
  };
  const onEnter = (event: PointerEvent) => {
    if (event.pointerType === "mouse") hold();
  };
  const watch = new IntersectionObserver(
    ([entry]) => {
      seen = entry?.isIntersecting ?? false;
      schedule();
    },
    { threshold: 0.5 },
  );

  root.addEventListener("change", choose);
  root.addEventListener("pointerenter", onEnter);
  root.addEventListener("pointerleave", release);
  root.addEventListener("focusin", hold);
  root.addEventListener("focusout", release);
  document.addEventListener("visibilitychange", schedule);
  watch.observe(root);

  return () => {
    clearTimeout(timer);
    watch.disconnect();
    root.removeEventListener("change", choose);
    root.removeEventListener("pointerenter", onEnter);
    root.removeEventListener("pointerleave", release);
    root.removeEventListener("focusin", hold);
    root.removeEventListener("focusout", release);
    document.removeEventListener("visibilitychange", schedule);
    const [first] = tabs;
    if (first) first.checked = true;
  };
}
