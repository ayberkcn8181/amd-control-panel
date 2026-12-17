<script lang="ts" generics="T extends string">
  let { options, value, onselect, disabled = false, label }: {
    options: { value: T; label: string }[];
    value: T | null;
    onselect: (v: T) => void;
    disabled?: boolean;
    label: string;
  } = $props();
</script>

<div class="seg" role="radiogroup" aria-label={label}>
  {#each options as o (o.value)}
    <button
      type="button"
      role="radio"
      aria-checked={o.value === value}
      class:active={o.value === value}
      {disabled}
      onclick={() => o.value !== value && onselect(o.value)}
    >
      {o.label}
    </button>
  {/each}
</div>

<style>
  .seg {
    display: inline-flex;
    align-self: flex-start;
    width: fit-content;
    background: var(--panel-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    padding: 3px;
    gap: 3px;
  }
  button {
    border: none;
    background: transparent;
    padding: 7px 16px;
    border-radius: 4px;
    color: var(--muted);
    font-weight: 500;
    white-space: nowrap;
  }
  button:hover:not(:disabled):not(.active) {
    color: var(--text);
    background: var(--panel-3);
  }
  button.active {
    background: var(--accent);
    color: #fff;
  }
  button:disabled {
    cursor: default;
    opacity: 0.6;
  }
</style>
