<script lang="ts">
let { width, height = 8 }: { width: string; height?: number } = $props();
</script>

<span class="sk" style:width style:height="{height}px" aria-hidden="true"></span>

<style>
  .sk { position: relative; display: block; overflow: hidden; border-radius: var(--radius-pill); background: var(--line-divider); }
  .sk::after { content: ""; position: absolute; inset: 0; background: linear-gradient(90deg, transparent, var(--line-strong), transparent); transform: translateX(-100%); animation: shimmer 1.8s ease-in-out infinite; }
  @keyframes shimmer { to { transform: translateX(100%); } }
  @media (prefers-reduced-motion: reduce) { .sk::after { animation: none; display: none; } }
</style>
