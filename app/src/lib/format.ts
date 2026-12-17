const DASH = "—";

export function num(v: number | null | undefined, digits = 0): string {
  return v == null || Number.isNaN(v) ? DASH : v.toFixed(digits);
}

export const pct = (v: number | null | undefined) => (v == null ? DASH : `${Math.round(v)}%`);
export const mhz = (v: number | null | undefined) => (v == null ? DASH : `${Math.round(v)} MHz`);
export const watts = (v: number | null | undefined, digits = 1) => (v == null ? DASH : `${v.toFixed(digits)} W`);
export const celsius = (v: number | null | undefined) => (v == null ? DASH : `${v.toFixed(0)} °C`);

export function bytes(v: number | null | undefined): string {
  if (v == null) return DASH;
  const gib = v / 2 ** 30;
  return gib >= 1 ? `${gib.toFixed(gib >= 10 ? 0 : 1)} GB` : `${Math.round(v / 2 ** 20)} MB`;
}

export function clamp(v: number, min: number, max: number) {
  return Math.min(max, Math.max(min, v));
}

export function shallowEqual(a: object, b: object): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}
