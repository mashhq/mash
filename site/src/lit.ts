/**
 * The light on the page's cards: while the pointer is over a part marked
 * `data-lit`, tells that part where the pointer is, and its stylesheet draws
 * a soft light there. One listener serves every card. Returns what stops it.
 */
export function mountLit(root: HTMLElement): () => void {
  const onMove = (event: PointerEvent) => {
    if (event.pointerType !== "mouse" || !(event.target instanceof Element)) return;
    const card = event.target.closest<HTMLElement>("[data-lit]");
    if (!card) return;
    const box = card.getBoundingClientRect();
    card.style.setProperty("--lit-x", `${event.clientX - box.left}px`);
    card.style.setProperty("--lit-y", `${event.clientY - box.top}px`);
  };
  root.addEventListener("pointermove", onMove, { passive: true });
  return () => root.removeEventListener("pointermove", onMove);
}
