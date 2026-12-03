/**
 * Splits the landing page's band headings into words, so the stylesheet can
 * bring them in one after another as their band arrives. Each word becomes a
 * span numbered by `--w`; the spaces between stay as they were, so the
 * heading reads and wraps the same. Returns what puts the headings back.
 */
export function mountWords(root: HTMLElement): () => void {
  const undo: (() => void)[] = [];
  for (const heading of root.querySelectorAll<HTMLElement>("[data-reveal] h2")) {
    const before = [...heading.childNodes].map((node) => node.cloneNode(true));
    const walker = document.createTreeWalker(heading, NodeFilter.SHOW_TEXT);
    const texts: Text[] = [];
    while (walker.nextNode()) texts.push(walker.currentNode as Text);
    let count = 0;
    for (const text of texts) {
      const parts = (text.textContent ?? "").split(/(\s+)/);
      const pieces = parts.map((part) => {
        if (part === "" || /^\s+$/.test(part)) return document.createTextNode(part);
        const word = document.createElement("span");
        word.className = "w";
        word.style.setProperty("--w", String(count));
        word.textContent = part;
        count += 1;
        return word;
      });
      text.replaceWith(...pieces);
    }
    undo.push(() => heading.replaceChildren(...before));
  }
  return () => {
    for (const put of undo) put();
  };
}
