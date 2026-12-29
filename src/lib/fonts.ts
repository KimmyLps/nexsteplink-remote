/** The code fonts that come with the app, by the name shown and the name in their style sheets. */
export const BUNDLED_FONTS: Record<string, string> = {
  "JetBrains Mono": "JetBrains Mono Variable",
  "Fira Code": "Fira Code Variable",
  "Cascadia Code": "Cascadia Code Variable",
  "IBM Plex Mono": "IBM Plex Mono",
  "Source Code Pro": "Source Code Pro Variable",
  "Geist Mono": "Geist Mono Variable",
};
export const DEFAULT_FONT = "JetBrains Mono";

/** The icons that prompts such as Oh My Posh use. Only loaded when one is shown (see styles.css). */
export const SYMBOL_FONT = '"Symbols Nerd Font Mono"';

/**
 * The font list for a chosen code font. An installed font can be gone later, so the default follows it.
 * None of them has Thai. The font that does comes last, because its other letters aren't monospaced.
 */
export function codeFont(name: string): string {
  const families = new Set([BUNDLED_FONTS[name] ?? name, BUNDLED_FONTS[DEFAULT_FONT]]);
  const chosen = [...families].map((family) => `"${family}"`).join(", ");
  return `${chosen}, ui-monospace, Menlo, Consolas, "IBM Plex Sans Thai", ${SYMBOL_FONT}, monospace`;
}

/** In a terminal every letter gets one cell, so the widest Thai letters are drawn smaller (see styles.css). */
export function terminalFont(name: string): string {
  return codeFont(name).replace('"IBM Plex Sans Thai"', '"Thai Wide Letters", "IBM Plex Sans Thai"');
}

/** Resolves once text in these fonts can be measured. A font that can't load falls through to the next. */
export async function fontsLoaded(families: string): Promise<void> {
  const loads = [400, 700].map((weight) => document.fonts.load(`${weight} 13px ${families}`, "mกณ"));
  await Promise.allSettled(loads);
}
