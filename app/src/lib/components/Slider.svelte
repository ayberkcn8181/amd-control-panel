<script lang="ts">
  // Range slider paired with a number field, like Adrenalin's tuning rows.
  import { clamp } from "../format";

  let {
    label,
    hint,
    value = $bindable(),
    min,
    max,
    step = 1,
    unit,
    disabled = false,
    reference,
  }: {
    label: string;
    hint?: string;
    value: number;
    min: number;
    max: number;
    step?: number;
    unit: string;
    disabled?: boolean;
    /** Marks a reference point on the track, e.g. the default value. */
    reference?: number | null;
  } = $props();

  const pct = $derived(((value - min) / (max - min || 1)) * 100);
  const refPct = $derived(reference == null ? null : ((reference - min) / (max - min || 1)) * 100);

  function commit(e: Event) {
    const v = Number((e.currentTarget as HTMLInputElement).value);
    if (!Number.isNaN(v)) value = clamp(Math.round(v / step) * step, min, max);
  }
</script>

<div class="slider" class:disabled>
  <div class="top">
    <div class="label">
      <span>{label}</span>
      {#if hint}<span class="hint">{hint}</span>{/if}
    </div>
    <div class="field">
      <input type="number" {min} {max} {step} {disabled} value={value} onchange={commit} class="num" />
      <span class="unit">{unit}</span>
    </div>
  </div>
  <div class="track-wrap">
    <input type="range" {min} {max} {step} {disabled} bind:value style:--pct="{pct}%" aria-label={label} />
    {#if refPct != null}<span class="ref" style:left="{refPct}%" aria-hidden="true"></span>{/if}
  </div>
  <div class="bounds num"><span>{min} {unit}</span><span>{max} {unit}</span></div>
</div>

<style>
  .slider {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 12px 0;
    border-top: 1px solid var(--border);
  }
  .slider:first-child {
    border-top: none;
  }
  .disabled {
    opacity: 0.5;
  }
  .top {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 16px;
  }
  .label {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .field {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  input[type="number"] {
    width: 86px;
    font: inherit;
    color: var(--text);
    background: var(--panel-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    padding: 5px 8px;
    text-align: right;
  }
  .unit {
    color: var(--muted);
    min-width: 32px;
  }
  .track-wrap {
    position: relative;
  }
  input[type="range"] {
    -webkit-appearance: none;
    appearance: none;
    width: 100%;
    height: 6px;
    border-radius: 3px;
    background: linear-gradient(to right, var(--accent) var(--pct), var(--panel-3) var(--pct));
    margin: 8px 0;
  }
  input[type="range"]::-webkit-slider-thumb {
    -webkit-appearance: none;
    width: 16px;
    height: 16px;
    border-radius: 50%;
    background: #fff;
    border: 3px solid var(--accent);
    cursor: pointer;
  }
  .ref {
    position: absolute;
    top: 3px;
    width: 2px;
    height: 16px;
    background: var(--muted);
    transform: translateX(-1px);
    pointer-events: none;
  }
  .bounds {
    display: flex;
    justify-content: space-between;
    font-size: 11px;
    color: var(--faint);
  }
</style>
