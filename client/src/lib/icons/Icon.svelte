<script lang="ts">
  import { ICONS, type IconName } from "./paths";

  let { name, size = 20, stroke = 1.75 }: { name: IconName; size?: number; stroke?: number } = $props();
</script>

<svg
  width={size}
  height={size}
  viewBox="0 0 24 24"
  fill="none"
  stroke="currentColor"
  stroke-width={stroke}
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"
  data-icon={name}
>
  {#each ICONS[name] as part, i (i)}
    {#if part.tag === "path"}
      <path d={part.d} fill={part.fill ? "currentColor" : "none"} stroke={part.fill ? "none" : undefined} />
    {:else if part.tag === "circle"}
      <circle cx={part.cx} cy={part.cy} r={part.r} />
    {:else}
      <rect x={part.x} y={part.y} width={part.width} height={part.height} rx={part.rx} />
    {/if}
  {/each}
</svg>
