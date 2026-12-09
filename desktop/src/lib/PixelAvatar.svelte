<script lang="ts" module>
  // Shared with the native Hibi desktop. Keep these sprites in sync with Rooxcode.
  import avatars from "./pixel-avatars.json";
  const { sprites, shared } = avatars;
</script>

<script lang="ts">
  /** `id` is the avatar the user picked; anything unknown draws the default slime. `still` turns the idle animation off. */
  let { id, size = 22, still = false }: { id: string | null; size?: number; still?: boolean } = $props();

  const sprite = $derived(sprites[(id && id in sprites ? id : "slime") as keyof typeof sprites]);
  // Layers: "K"/"F" are feet that stay planted, "e" eyes blink, the rest is the body, which dips while idle.
  const layers = $derived.by(() => {
    const colors: Record<string, string> = { ...shared, ...sprite.colors };
    const pixels = sprite.rows.flatMap((row, y) =>
      [...row].flatMap((key, x) => (key === "." ? [] : [{ key, x, y, fill: colors[key] }])),
    );
    return {
      feet: pixels.filter((p) => "KF".includes(p.key)),
      body: pixels.filter((p) => !"KFe".includes(p.key)),
      eyes: pixels.filter((p) => p.key === "e"),
    };
  });
</script>

{#snippet rects(pixels: { x: number; y: number; fill: string }[])}
  {#each pixels as p}<rect x={p.x} y={p.y} width="1.02" height="1.02" fill={p.fill} />{/each}
{/snippet}

<svg class="pixel" class:alive={!still} width={size} height={size} viewBox="-1 -1 18 18" shape-rendering="crispEdges" aria-hidden="true">
  {@render rects(layers.feet)}
  <g class="body">
    {@render rects(layers.body)}
    <g class="eyes">{@render rects(layers.eyes)}</g>
  </g>
</svg>

<style>
  /* Same idle as the account site: the body dips one pixel into its planted feet, and the eyes blink. */
  .pixel { display: block; }
  .body, .eyes { transform-box: fill-box; transform-origin: center; }
  .alive .body { animation: dip 1.2s steps(1, end) infinite; }
  .alive .eyes { animation: blink 4.2s steps(1, end) infinite; }
  @keyframes dip { 0%, 49% { transform: translateY(0); } 50%, 100% { transform: translateY(1px); } }
  @keyframes blink { 0%, 92%, 100% { transform: scaleY(1); } 94%, 97% { transform: scaleY(0.15); } }
  @media (prefers-reduced-motion: reduce) {
    .alive .body, .alive .eyes { animation: none; }
  }
</style>
