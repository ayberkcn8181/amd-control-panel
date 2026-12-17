<script lang="ts">
  // A 270° radial meter for a single 0–max value (usage, temperature).
  let { value, max = 100, label, display, color = "var(--accent)" }: {
    value: number | null;
    max?: number;
    label: string;
    display: string;
    color?: string;
  } = $props();

  const R = 52;
  const SWEEP = 270;
  const C = 2 * Math.PI * R;
  const arcLen = (C * SWEEP) / 360;

  const frac = $derived(value == null ? 0 : Math.min(1, Math.max(0, value / max)));
</script>

<div class="gauge" role="meter" aria-label={label} aria-valuenow={value ?? undefined} aria-valuemin={0} aria-valuemax={max}>
  <svg viewBox="0 0 128 128">
    <g transform="rotate(135 64 64)">
      <circle cx="64" cy="64" r={R} class="track" stroke-dasharray="{arcLen} {C}" />
      <circle
        cx="64"
        cy="64"
        r={R}
        class="fill"
        style:stroke={color}
        stroke-dasharray="{arcLen * frac} {C}"
      />
    </g>
  </svg>
  <div class="center">
    <span class="value num">{display}</span>
    <span class="label">{label}</span>
  </div>
</div>

<style>
  .gauge {
    position: relative;
    width: 132px;
    height: 132px;
    flex: none;
  }
  svg {
    width: 100%;
    height: 100%;
  }
  circle {
    fill: none;
    stroke-width: 9;
    stroke-linecap: round;
  }
  .track {
    stroke: var(--panel-3);
  }
  .fill {
    transition: stroke-dasharray 0.4s ease;
  }
  .center {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
  }
  .value {
    font-size: 24px;
    font-weight: 600;
  }
  .label {
    font-size: 11.5px;
    color: var(--muted);
  }
</style>
