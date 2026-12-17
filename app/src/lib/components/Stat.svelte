<script lang="ts">
  let { label, value }: { label: string; value: string } = $props();
</script>

<div class="stat">
  <span class="label">{label}</span>
  <span class="value num">{value}</span>
</div>

<style>
  .stat {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .label {
    font-size: 12px;
    color: var(--muted);
  }
  .value {
    font-size: 17px;
    font-weight: 600;
    overflow-wrap: anywhere;
  }
</style>
