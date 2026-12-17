<script lang="ts">
  import type { Snippet } from "svelte";

  let { kind = "warn", title, children }: { kind?: "warn" | "info" | "err"; title?: string; children: Snippet } = $props();
</script>

<div class="banner {kind}" role="status">
  <span class="icon" aria-hidden="true">{kind === "info" ? "i" : "!"}</span>
  <div>
    {#if title}<strong>{title}</strong>{/if}
    <p>{@render children()}</p>
  </div>
</div>

<style>
  .banner {
    display: flex;
    gap: 12px;
    align-items: flex-start;
    padding: 12px 16px;
    border-radius: var(--radius);
    border: 1px solid;
    font-size: 13px;
  }
  .warn {
    background: rgba(245, 185, 66, 0.08);
    border-color: rgba(245, 185, 66, 0.35);
  }
  .err {
    background: rgba(255, 90, 95, 0.08);
    border-color: rgba(255, 90, 95, 0.35);
  }
  .info {
    background: rgba(51, 140, 237, 0.08);
    border-color: rgba(51, 140, 237, 0.35);
  }
  .icon {
    flex: none;
    width: 20px;
    height: 20px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    font-weight: 700;
    font-size: 12px;
    color: #111;
  }
  .warn .icon {
    background: var(--warn);
  }
  .err .icon {
    background: var(--err);
  }
  .info .icon {
    background: var(--series-gpu);
  }
  strong {
    display: block;
    margin-bottom: 2px;
  }
  p {
    color: var(--muted);
    user-select: text;
  }
</style>
