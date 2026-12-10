import type { Attachment } from "svelte/attachments";

/**
 * Calls back once, when the element comes near the screen: for a picture
 * whose data is slow to make, so it is only asked for if the reader gets there.
 */
export function onSeen(callback: () => void, margin = "240px"): Attachment<HTMLElement> {
  return (element) => {
    if (typeof IntersectionObserver === "undefined") {
      callback();
      return;
    }
    const watcher = new IntersectionObserver(
      (entries) => {
        if (!entries.some((entry) => entry.isIntersecting)) return;
        watcher.disconnect();
        callback();
      },
      { rootMargin: margin },
    );
    watcher.observe(element);
    return () => watcher.disconnect();
  };
}
