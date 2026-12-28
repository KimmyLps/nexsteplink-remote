import type { Environment } from "../ipc/bindings/Environment";
import type { Language } from "../ipc/bindings/Language";

export function formatSize(bytes: number | null): string {
  if (bytes === null) return "";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit++;
  }
  return `${unit === 0 || value >= 100 ? Math.round(value) : value.toFixed(1)} ${units[unit]}`;
}

export function formatDate(at: number | null, language: Language): string {
  if (at === null) return "";
  const locale = language === "th" ? "th-TH-u-ca-gregory" : "en-GB";
  const sameDay = new Date(at).toDateString() === new Date().toDateString();
  const options: Intl.DateTimeFormatOptions = sameDay
    ? { hour: "2-digit", minute: "2-digit" }
    : { day: "numeric", month: "short", year: "numeric" };
  return new Intl.DateTimeFormat(locale, options).format(at);
}

/** The class that carries an environment's colour, and its short and full names. */
export const ENVIRONMENTS: Record<Environment | "local", { tape: string; short: string; name: string }> = {
  production: { tape: "prod", short: "Prod", name: "Production" },
  staging: { tape: "stg", short: "Stg", name: "Staging" },
  development: { tape: "dev", short: "Dev", name: "Dev" },
  local: { tape: "loc", short: "Local", name: "Local" },
};
