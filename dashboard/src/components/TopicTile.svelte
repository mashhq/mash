<script lang="ts">
import Icon from "$lib/components/Icon.svelte";
import { type TileTint, type TopicIconName, tintColor, topicIcon } from "../lib/topicIcons";

// A topic icon on its tile: the glyph says what a memory or an item of Your
// month is about, and the tint says what it is (see TileTint). The glyph
// comes from the fixed list; an item with no icon, or with one this build
// does not know, draws `fallback`. The tile is decoration beside the item's
// own words, so it is hidden from assistive technology; pointing at it names
// the icon. Full size is 42px with a 24px glyph, 38 and 22 on a phone;
// `compact`, for dense lists and queue cards, is 34 and 20.
let {
  icon,
  fallback,
  tint = "neutral",
  compact = false,
  dim = false,
}: {
  icon: string | null | undefined;
  /** The icon drawn when there is none: the kind's or the section's own. */
  fallback: TopicIconName;
  tint?: TileTint;
  compact?: boolean;
  /** For a record that no longer holds. */
  dim?: boolean;
} = $props();
const drawn = $derived(topicIcon(icon) ?? topicIcon(fallback));
</script>

{#if drawn}<span class="tt" class:compact class:dim style:--tile-ink={tintColor(tint)} title={drawn.label} aria-hidden="true"><Icon icon={drawn.glyph} size={compact ? 20 : 24} /></span>{/if}

<style>
  .tt {
    --tile: 42px;
    --glyph: 24px;
    display: inline-grid;
    flex: none;
    place-items: center;
    width: var(--tile);
    height: var(--tile);
    border-radius: var(--radius-box);
    background: color-mix(in srgb, var(--tile-ink) var(--icon-tile-fill), transparent);
    color: var(--tile-ink);
  }
  .tt.compact {
    --tile: 34px;
    --glyph: 20px;
    border-radius: var(--radius-5);
  }
  .tt.dim {
    opacity: var(--icon-tile-dim);
  }
  .tt :global(svg) {
    display: block;
    width: var(--glyph);
    height: var(--glyph);
  }
  @media (max-width: 600px) {
    .tt:not(.compact) {
      --tile: 38px;
      --glyph: 22px;
    }
  }
</style>
