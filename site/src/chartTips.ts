/**
 * Tooltips for the landing page's Insights charts.
 *
 * The charts are drawn at build time and read whole without this script: a
 * labelled chart is one image to assistive technology. The script adds what
 * pointing at one shows. Each mark that has something to say carries its
 * text in `data-tip` (see `tipText` in insightData.ts); pointing at it with a
 * mouse, tapping it, or stepping to it with the arrow keys once the chart has
 * the focus shows that text in the chart's popover (ChartTip.astro), kept
 * inside the screen. Escape, a tap elsewhere, scrolling or leaving the chart
 * puts it away. A chart's `data-tip-cols` is how many marks make a row, for
 * the up and down arrows. A legend item's `data-series` lights the marks of
 * its series while the mouse is over it, or until it is tapped again.
 */

type Stop = () => void;

/** Room between the tooltip and its mark, and the screen's edge, in pixels. */
const GAP = 8;

let made = 0;

/** Writes a tip's text into the popover: a heading, then a line per series. */
function fill(tip: HTMLElement, text: string): void {
  const [heading = "", ...lines] = text.split("\n");
  const head = document.createElement("b");
  head.textContent = heading;
  tip.replaceChildren(
    head,
    ...lines.map((line) => {
      const row = document.createElement("span");
      const [colour, name, value] = line.split("\t");
      if (name === undefined) {
        row.textContent = line;
        return row;
      }
      const dot = document.createElement("i");
      dot.className = `c${colour}`;
      const figure = document.createElement("em");
      figure.textContent = value ?? "";
      row.className = "row";
      row.append(dot, name, figure);
      return row;
    }),
  );
}

/** Puts the tooltip over `mark`, or under it where there is no room above, inside the screen. */
function place(tip: HTMLElement, mark: DOMRect): void {
  const width = tip.offsetWidth;
  const height = tip.offsetHeight;
  const screen = document.documentElement.clientWidth;
  const left = Math.max(
    GAP,
    Math.min(mark.left + mark.width / 2 - width / 2, screen - width - GAP),
  );
  const above = mark.top - height - GAP;
  tip.style.left = `${Math.round(left)}px`;
  tip.style.top = `${Math.round(above >= GAP ? above : mark.bottom + GAP)}px`;
}

/** Starts one chart's tooltips; returns what stops them. */
function mountChart(box: HTMLElement): Stop {
  const tip = box.querySelector<HTMLElement>("[data-chart-tip]");
  const marks = [...box.querySelectorAll<HTMLElement>("[data-tip]")];
  if (!tip || !marks.length || !("showPopover" in tip)) return () => {};
  const across = Number(box.dataset.tipCols) || 1;
  const series = [...box.querySelectorAll<HTMLElement>("[data-series]")];
  made += 1;
  tip.id ||= `chart-tip-${made}`;
  let current = -1;
  /** The pointer last pressed: a tap pins a tip, a mouse's click does not take it away. */
  let pointer = "mouse";
  let lit: string | undefined;

  const hide = () => {
    marks[current]?.classList.remove("tip-on");
    current = -1;
    if (tip.matches(":popover-open")) tip.hidePopover();
    box.removeAttribute("aria-describedby");
  };
  const show = (index: number) => {
    const mark = marks[index];
    if (!mark) return;
    if (index !== current) {
      marks[current]?.classList.remove("tip-on");
      mark.classList.add("tip-on");
      current = index;
      fill(tip, mark.dataset.tip ?? "");
    }
    if (!tip.matches(":popover-open")) tip.showPopover();
    place(tip, (mark.querySelector("[data-tip-at]") ?? mark).getBoundingClientRect());
    box.setAttribute("aria-describedby", tip.id);
  };
  const markOf = (target: EventTarget | null) => {
    const mark = target instanceof Element ? target.closest<HTMLElement>("[data-tip]") : null;
    return mark ? marks.indexOf(mark) : -1;
  };
  /** Whether the keyboard has the chart: then the tip stays until it moves on. */
  const keyed = () => box.matches(":focus-visible");
  const light = (name: string | undefined) => {
    lit = name;
    for (const item of series) item.classList.toggle("lit", item.dataset.series === name);
    if (name === undefined) delete box.dataset.hi;
    else box.dataset.hi = name;
  };
  const keyOf = (target: EventTarget | null) =>
    target instanceof Element ? target.closest<HTMLElement>("[data-legend] [data-series]") : null;

  const over = (event: PointerEvent) => {
    if (event.pointerType !== "mouse") return;
    const key = keyOf(event.target);
    if (key) return light(key.dataset.series);
    const index = markOf(event.target);
    if (index >= 0) show(index);
  };
  const out = (event: PointerEvent) => {
    if (event.pointerType !== "mouse") return;
    const key = keyOf(event.target);
    if (key && !key.contains(event.relatedTarget as Node | null)) light(undefined);
  };
  const leave = (event: PointerEvent) => {
    if (event.pointerType === "mouse" && !keyed()) hide();
  };
  const down = (event: PointerEvent) => {
    pointer = event.pointerType;
  };
  const click = (event: MouseEvent) => {
    const key = keyOf(event.target);
    if (key) return light(lit === key.dataset.series ? undefined : key.dataset.series);
    const index = markOf(event.target);
    if (index < 0) hide();
    else if (index === current && pointer !== "mouse") hide();
    else show(index);
  };
  const step = (event: KeyboardEvent) => {
    if (event.key === "Escape") {
      if (current >= 0) event.stopPropagation();
      return hide();
    }
    const by = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -across, ArrowDown: across }[event.key];
    if (by === undefined) return;
    event.preventDefault();
    show(Math.max(0, Math.min(marks.length - 1, current < 0 ? 0 : current + by)));
  };
  const focus = () => {
    if (keyed() && current < 0) show(0);
  };
  // A tap elsewhere, Escape anywhere, or the page moving puts the tip away.
  const away = (event: Event) => {
    if (current < 0) return;
    if (
      event instanceof KeyboardEvent ? event.key === "Escape" : !box.contains(event.target as Node)
    )
      hide();
  };
  const moved = (event: Event) => {
    // Only a scroll that carries the chart moves the tip: the page itself or
    // an ancestor such as the card rail, never an unrelated scroller elsewhere.
    const target = event.target;
    if (event.type === "scroll" && target instanceof Element && !target.contains(box)) return;
    if (current >= 0 && !keyed()) hide();
    else if (current >= 0) show(current);
  };

  box.tabIndex = 0;
  box.classList.add("tips-live");
  box.addEventListener("pointerover", over);
  box.addEventListener("pointerout", out);
  box.addEventListener("pointerleave", leave);
  box.addEventListener("pointerdown", down);
  box.addEventListener("click", click);
  box.addEventListener("keydown", step);
  box.addEventListener("focus", focus);
  box.addEventListener("blur", hide);
  document.addEventListener("pointerdown", away);
  document.addEventListener("keydown", away);
  window.addEventListener("scroll", moved, { capture: true, passive: true });
  window.addEventListener("resize", moved, { passive: true });
  return () => {
    hide();
    light(undefined);
    box.removeAttribute("tabindex");
    box.classList.remove("tips-live");
    box.removeEventListener("pointerover", over);
    box.removeEventListener("pointerout", out);
    box.removeEventListener("pointerleave", leave);
    box.removeEventListener("pointerdown", down);
    box.removeEventListener("click", click);
    box.removeEventListener("keydown", step);
    box.removeEventListener("focus", focus);
    box.removeEventListener("blur", hide);
    document.removeEventListener("pointerdown", away);
    document.removeEventListener("keydown", away);
    window.removeEventListener("scroll", moved, { capture: true });
    window.removeEventListener("resize", moved);
  };
}

/** Starts the tooltips of every chart in `root` that has them; returns what stops them. */
export function mountChartTips(root: HTMLElement): Stop {
  const stops = [...root.querySelectorAll<HTMLElement>("[data-tips]")].map(mountChart);
  return () => {
    for (const stop of stops) stop();
  };
}
