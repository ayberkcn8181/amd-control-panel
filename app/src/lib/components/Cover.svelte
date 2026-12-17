<script lang="ts" module>
  // Data URLs by path, shared by every card; covers are loaded once per session.
  const cache = new Map<string, Promise<string>>();
</script>

<script lang="ts">
  import { api } from "../api";

  let { path, name }: { path: string | null; name: string } = $props();

  let src = $state<string | null>(null);
  let el: HTMLDivElement;

  const initials = $derived(
    name
      .split(/\s+/)
      .filter((w) => /[\p{L}\p{N}]/u.test(w))
      .slice(0, 2)
      .map((w) => w[0]!.toUpperCase())
      .join(""),
  );

  $effect(() => {
    const p = path;
    src = null;
    if (!p) return;
    // Load only when the card scrolls into view.
    const io = new IntersectionObserver((entries) => {
      if (!entries.some((e) => e.isIntersecting)) return;
      io.disconnect();
      if (!cache.has(p)) cache.set(p, api.gameCover(p));
      cache.get(p)!.then((url) => (src = url)).catch(() => {});
    });
    io.observe(el);
    return () => io.disconnect();
  });
</script>

<div class="cover" bind:this={el}>
  {#if src}
    <img {src} alt="" />
  {:else}
    <span class="initials" aria-hidden="true">{initials}</span>
  {/if}
</div>

<style>
  .cover {
    aspect-ratio: 2 / 3;
    width: 100%;
    background: linear-gradient(160deg, var(--panel-3), var(--panel-2));
    display: grid;
    place-items: center;
    overflow: hidden;
  }
  img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .initials {
    font-size: 34px;
    font-weight: 700;
    color: var(--faint);
  }
</style>
