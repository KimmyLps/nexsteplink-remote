// Splits a shell command into the parts that get their own colour.

export type Kind = "command" | "danger" | "flag" | "path" | "text" | "operator" | "";

export interface Piece {
  kind: Kind;
  text: string;
}

const PIECES =
  /(\s+)|("(?:\\.|[^"\\])*"?|'[^']*'?)|(\$\{[^}]*\}?|\$\w+)|(&&|\|\||[|;&<>]+)|((?:\\.|[^\s"'$|;&<>\\]|\$(?![\w{])|\\$)+)/g;
/** Commands that delete, stop things or run as root. */
const DANGER = /^(sudo|su|doas|rm|dd|mkfs(\..+)?|shutdown|reboot|halt|poweroff|kill|killall|pkill)$/;
/** Commands whose next word is a command too. */
const WRAPPER = /^(sudo|doas|env|time|nohup|xargs)$/;

/** The pieces joined together are always the input. */
export function splitCommand(source: string): Piece[] {
  let expectsCommand = true;
  return [...source.matchAll(PIECES)].map(([text, space, quoted, variable, operator]) => {
    if (space) return { kind: "", text };
    if (operator) {
      expectsCommand = !/[<>]/.test(text);
      return { kind: "operator", text };
    }
    if (expectsCommand && !quoted && !variable) {
      if (/^\w+=/.test(text)) return { kind: "text", text };
      if (text.startsWith("-")) return { kind: "flag", text };
      const name = text.slice(text.lastIndexOf("/") + 1);
      expectsCommand = WRAPPER.test(name);
      return { kind: DANGER.test(name) ? "danger" : "command", text };
    }
    expectsCommand = false;
    if (quoted || variable) return { kind: "text", text };
    if (text.startsWith("-")) return { kind: "flag", text };
    return { kind: /^(~|\.{1,2})?\/|^(~|\.\.?)$/.test(text) ? "path" : "", text };
  });
}
