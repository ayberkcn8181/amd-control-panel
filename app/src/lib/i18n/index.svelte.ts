import { en, type MessageKey } from "./en";
import { tr } from "./tr";

export type Lang = "tr" | "en";
const dictionaries: Record<Lang, Record<MessageKey, string>> = { tr, en };

function initialLang(): Lang {
  const saved = localStorage.getItem("amdcp.lang");
  if (saved === "tr" || saved === "en") return saved;
  return navigator.language.toLowerCase().startsWith("tr") ? "tr" : "en";
}

export const i18n = $state({ lang: initialLang() });

export function setLang(lang: Lang) {
  i18n.lang = lang;
  localStorage.setItem("amdcp.lang", lang);
  document.documentElement.lang = lang;
}

/** Looks up a message and fills `{name}` placeholders. Reactive on `i18n.lang`. */
export function t(key: MessageKey, params?: Record<string, string | number>): string {
  let msg: string = dictionaries[i18n.lang][key] ?? en[key] ?? key;
  if (params) for (const [k, v] of Object.entries(params)) msg = msg.replaceAll(`{${k}}`, String(v));
  return msg;
}

/** For keys built at runtime (e.g. `gpu.level.${level}`); falls back to the raw value. */
export function tDynamic(key: string, fallback: string): string {
  return key in en ? t(key as MessageKey) : fallback;
}

export type { MessageKey };
