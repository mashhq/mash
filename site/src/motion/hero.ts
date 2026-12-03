/** The two scenes built around the app icon: the hero at the top and the closing card. */
import { gsap } from "gsap";
import { all, below, loopWhileSeen, playOnce, rise, type Screen } from "./stage";

/**
 * A. The hero. Its entrance is the stylesheet's own (Hero.astro), so that it
 * starts with the first paint instead of waiting for this script; here the
 * pools of light drift a little on a wide screen.
 */
export function hero(root: HTMLElement, screen: Screen): void {
  if (!screen.wide) return;
  // The streaks drift a few pixels for as long as the hero is on screen.
  const drift = all(root, ".streak").map((streak, index) =>
    gsap
      .fromTo(
        streak,
        { x: -14, y: 5 },
        { x: 14, y: -5, duration: 9 + index * 1.4, ease: "sine.inOut", yoyo: true, repeat: -1 },
      )
      .progress(0.5),
  );
  loopWhileSeen(root, drift);
}

/** H. The closing card: the app icon rises with the hero's glow. */
export function closing(card: HTMLElement, screen: Screen): void {
  if (!below(card)) return;
  const timeline = gsap.timeline({ paused: true });
  timeline.fromTo(
    all(card, ".close-icon"),
    { opacity: 0, y: screen.wide ? 28 : 16, scale: 0.92 },
    {
      opacity: 1,
      y: 0,
      scale: 1,
      duration: 0.7,
      ease: "power3.out",
      clearProps: "opacity,transform",
    },
    0,
  );
  timeline.fromTo(
    all(card, ".close-icon .halo"),
    { opacity: 0, scale: 0.8 },
    { opacity: 1, scale: 1, duration: 0.75, ease: "power2.out", clearProps: "opacity,transform" },
    0.15,
  );
  timeline.fromTo(
    all(card, ".close-glow"),
    { opacity: 0 },
    { opacity: 1, duration: 0.75, ease: "power2.out", clearProps: "opacity" },
    0.15,
  );
  rise(timeline, all(card, "h2"), 0.2, { y: 16, duration: 0.5, ease: "power3.out" });
  rise(timeline, all(card, ".actions"), 0.32, { y: 16, duration: 0.5 });
  playOnce(card, timeline, "top 82%");
}
