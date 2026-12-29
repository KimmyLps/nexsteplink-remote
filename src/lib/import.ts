import type { Environment } from "../ipc/bindings/Environment";

const WORDS: [Environment, RegExp][] = [
  ["production", /^(prod|production|prd|live)$/],
  ["staging", /^(stg|stage|staging|uat|preprod)$/],
  ["development", /^(dev|devel|development|test)$/],
];

/** The environment that a server's name or folders spell out, or nothing when they don't or disagree. */
export function namedEnvironment(texts: string[]): Environment | null {
  const words = texts.flatMap((text) => text.toLowerCase().split(/[^a-z]+/));
  const found = WORDS.filter(([, word]) => words.some((one) => word.test(one)));
  return found.length === 1 ? found[0]![0] : null;
}
