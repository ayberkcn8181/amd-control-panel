<script lang="ts">
  import { app } from "../store.svelte";
</script>

<div class="toasts" aria-live="polite">
  {#each app.toasts as toast (toast.id)}
    <div class="toast {toast.kind}" role={toast.kind === "error" ? "alert" : "status"}>
      <span class="icon" aria-hidden="true">{toast.kind === "ok" ? "✓" : "!"}</span>
      <span class="text">{toast.text}</span>
    </div>
  {/each}
</div>

<style>
  .toasts {
    position: fixed;
    right: 24px;
    bottom: 76px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    z-index: 20;
    max-width: 460px;
  }
  .toast {
    display: flex;
    gap: 10px;
    align-items: flex-start;
    background: var(--panel-3);
    border: 1px solid var(--border);
    border-left: 3px solid var(--ok);
    border-radius: var(--radius-sm);
    padding: 10px 14px;
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.4);
  }
  .toast.error {
    border-left-color: var(--err);
  }
  .icon {
    font-weight: 700;
    color: var(--ok);
  }
  .error .icon {
    color: var(--err);
  }
  .text {
    white-space: pre-line;
    user-select: text;
  }
</style>
