// The colours of the terminal and of the prompt drawn over the server's own.
import type { Environment } from "../ipc/bindings/Environment";
import type { TerminalTheme } from "../ipc/bindings/TerminalTheme";
import { ENVIRONMENTS } from "../lib/format";

/** Finds a colour by the name of its CSS variable. */
export type Colors = (name: string) => string;

/** Background, text, muted, red, green, yellow, blue, magenta and cyan. The first follows the app's theme. */
export const THEMES: { id: TerminalTheme; name: string; colors?: string }[] = [
  { id: "nex", name: "Nex" },
  { id: "tokyo", name: "Tokyo Night", colors: "1A1B26 C0CAF5 9AA5CE F7768E 9ECE6A E0AF68 7AA2F7 BB9AF7 7DCFFF" },
  { id: "mocha", name: "Catppuccin Mocha", colors: "1E1E2E CDD6F4 A6ADC8 F38BA8 A6E3A1 F9E2AF 89B4FA CBA6F7 94E2D5" },
  { id: "dracula", name: "Dracula", colors: "282A36 F8F8F2 B0B7D6 FF5555 50FA7B F1FA8C BD93F9 FF79C6 8BE9FD" },
  { id: "nord", name: "Nord", colors: "2E3440 D8DEE9 A9B4C8 BF616A A3BE8C EBCB8B 81A1C1 B48EAD 88C0D0" },
  { id: "gruvbox", name: "Gruvbox", colors: "282828 EBDBB2 A89984 FB4934 B8BB26 FABD2F 83A598 D3869B 8EC07C" },
  { id: "rose", name: "Rosé Pine", colors: "191724 E0DEF4 908CAA EB6F92 31748F F6C177 9CCFD8 C4A7E7 EBBCBA" },
  { id: "onedark", name: "One Dark", colors: "282C34 ABB2BF 9198A5 E06C75 98C379 E5C07B 61AFEF C678DD 56B6C2" },
  { id: "github", name: "GitHub Dark", colors: "0D1117 C9D1D9 8B949E FF7B72 3FB950 D29922 58A6FF BC8CFF 39C5CF" },
  { id: "forest", name: "Everforest", colors: "2D353B D3C6AA 9DA9A0 E67E80 A7C080 DBBC7F 7FBBB3 D699B6 83C092" },
  { id: "latte", name: "Catppuccin Latte", colors: "EFF1F5 4C4F69 5C5F77 D20F39 40A02B DF8E1D 1E66F5 8839EF 179299" },
  { id: "solar", name: "Solarized Light", colors: "FDF6E3 586E75 657B83 DC322F 859900 B58900 268BD2 D33682 2AA198" },
];

const channels = (hex: string) => [1, 3, 5].map((at) => parseInt(hex.slice(at, at + 2), 16));

function luminance(hex: string): number {
  const [red, green, blue] = channels(hex)
    .map((value) => value / 255)
    .map((value) => (value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4));
  return 0.2126 * red! + 0.7152 * green! + 0.0722 * blue!;
}

export function contrast(one: string, other: string): number {
  const [light, dark] = [luminance(one), luminance(other)].sort((a, b) => b - a);
  return (light! + 0.05) / (dark! + 0.05);
}

/** `part` of `other` in `color`, where 1 is all of it. */
export function mix(color: string, other: string, part: number): string {
  const others = channels(other);
  const mixed = channels(color).map((value, index) => Math.round(value + (others[index]! - value) * part));
  return `#${mixed.map((value) => value.toString(16).padStart(2, "0")).join("")}`;
}

export function isLight(background: string): boolean {
  return luminance(background) > 0.4;
}

/** Moves a colour towards black or white until it can be read on the background. */
function readable(color: string, background: string): string {
  const target = isLight(background) ? "#000000" : "#ffffff";
  let result = color;
  while (contrast(result, background) < 4.5) result = mix(result, target, 0.08);
  return result;
}

const NAMES = ["--ink", "--mut", "--c-r", "--c-g", "--c-y", "--c-b", "--c-m", "--c-k"];

/** A theme as CSS variables. Empty for the one that follows the app. */
export function themeVariables(theme: TerminalTheme): Record<string, string> {
  const [background, ...texts] = (THEMES.find(({ id }) => id === theme)?.colors ?? "").split(" ").map((hex) => `#${hex}`);
  if (!background || !texts.length) return {};
  const colors = Object.fromEntries(NAMES.map((name, index) => [name, readable(texts[index]!, background)]));
  const [ink, accent] = [colors["--ink"]!, colors["--c-k"]!];
  return {
    ...colors,
    "--term": background,
    "--acc": accent,
    "--err": colors["--c-r"]!,
    "--ok": colors["--c-g"]!,
    "--line": mix(background, ink, 0.22),
    "--raise": mix(background, ink, 0.14),
    "--accSoft": mix(background, accent, 0.28),
  };
}

export interface PromptColors {
  background: string;
  user: string;
  host: string;
  path: string;
  /** Text on the user and folder, and on the host. */
  ink: string;
  hostInk: string;
  muted: string;
  accent: string;
  folder: string;
}

export function promptColors(color: Colors, environment: Environment | "local"): PromptColors {
  const [background, ink] = [color("--term"), color("--ink")];
  return {
    background,
    ink,
    user: mix(background, ink, 0.2),
    host: color(`--${ENVIRONMENTS[environment].tape}`),
    path: mix(background, color("--c-k"), 0.24),
    hostInk: color("--tape"),
    muted: color("--mut"),
    accent: color("--acc"),
    folder: color("--c-b"),
  };
}
