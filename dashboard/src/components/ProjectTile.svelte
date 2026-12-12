<script lang="ts">
import FolderIcon from "phosphor-svelte/lib/FolderIcon";
import Icon from "$lib/components/Icon.svelte";
import { type Colour, colourTint } from "../lib/projects";
import { tintColor, topicIcon } from "../lib/topicIcons";

// A project's mark in the content: its topic icon on a tile of its colour,
// or a folder on a neutral tile until the person gives it either. The rail
// never draws one: its project marks stay plain. The tile is decoration
// beside the project's name, so it is hidden from assistive technology.
// `large` heads a project's page, `row` leads a row of the Projects page,
// and `mini` sits in a chat's or a memory's line of details.
let {
  colour,
  icon,
  size = "row",
}: {
  colour: Colour | null | undefined;
  icon: string | null | undefined;
  size?: "large" | "row" | "mini";
} = $props();
const drawn = $derived(topicIcon(icon));
const tint = $derived(colourTint(colour));
const glyph = $derived(size === "large" ? 28 : size === "row" ? 20 : 12);
</script>

<span class="pt {size}" style:--tile-ink={tintColor(tint ?? "neutral")} title={drawn?.label} aria-hidden="true"><Icon icon={drawn?.glyph ?? FolderIcon} size={glyph} /></span>

<style>
  .pt {
    display: inline-grid;
    flex: none;
    place-items: center;
    width: 34px;
    height: 34px;
    border-radius: var(--radius-5);
    background: color-mix(in srgb, var(--tile-ink) var(--icon-tile-fill), transparent);
    color: var(--tile-ink);
  }
  .pt.large {
    width: 52px;
    height: 52px;
    border-radius: var(--radius-box);
  }
  .pt.mini {
    width: 18px;
    height: 18px;
    border-radius: var(--radius-tile-sm);
  }
  @media (max-width: 600px) {
    .pt.large {
      width: 44px;
      height: 44px;
    }
  }
</style>
