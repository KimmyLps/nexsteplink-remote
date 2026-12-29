// Recognises the prompts that servers come with, by their text on the screen.

export type PartKind = "lead" | "open" | "user" | "host" | "path" | "gap" | "end";

export interface PromptPart {
  kind: PartKind;
  text: string;
}

const VENV = String.raw`(?<lead>(?:\([\w.-]+\) )?)`;
const LOGIN = String.raw`(?<user>[\w.-]+)(?<at>@)(?<host>[\w.-]+)`;
/** Each ends with the space after which the command starts. */
const SHAPES = [
  // Debian, Ubuntu, Alpine and most others: deploy@web-01:~/shop$
  String.raw`${VENV}${LOGIN}(?<gap>:)(?<path>[~\/][^$#]*?)(?<end>[$#])`,
  // Red Hat, Fedora and Amazon Linux: [deploy@web-01 shop]$
  String.raw`${VENV}(?<open>\[)${LOGIN}(?<gap> )(?<path>[^\]]+)(?<end>\][$#])`,
  // zsh on macOS: kimmy@laptop shop %
  String.raw`${VENV}${LOGIN}(?<gap> )(?<path>[^%#]+?)(?<end> [%#])`,
  // PowerShell: PS C:\Users\kimmy>
  String.raw`${VENV}(?<host>PS)(?<gap> )(?<path>(?:[A-Za-z]+:|\/|~)[^>]*)(?<end>>)`,
].map((shape) => ({ whole: new RegExp(`^${shape} $`), start: new RegExp(`^${shape} `) }));
const ORDER = [
  ["lead", "lead"],
  ["open", "open"],
  ["user", "user"],
  ["gap", "at"],
  ["host", "host"],
  ["gap", "gap"],
  ["path", "path"],
  ["end", "end"],
] as const;

/** The parts of a prompt, without its last space. `isTypedAfter` allows more text behind it. */
export function readPrompt(text: string, isTypedAfter = false): PromptPart[] | null {
  for (const { whole, start } of SHAPES) {
    const groups = (isTypedAfter ? start : whole).exec(text)?.groups;
    if (groups) return ORDER.flatMap(([kind, name]) => (groups[name] ? [{ kind, text: groups[name] }] : []));
  }
  return null;
}

export function partOf(parts: PromptPart[] | null, kind: PartKind): string | null {
  return parts?.find((part) => part.kind === kind)?.text ?? null;
}

export function promptText(parts: PromptPart[]): string {
  return `${parts.map((part) => part.text).join("")} `;
}

/** How long a command took: `0.3s`, `2m 5s`, `1h 4m`. */
export function formatDuration(milliseconds: number): string {
  const seconds = milliseconds / 1000;
  if (seconds < 59.95) return `${seconds.toFixed(1)}s`;
  const whole = Math.round(seconds);
  const minutes = Math.floor(whole / 60);
  return minutes < 60 ? `${minutes}m ${whole % 60}s` : `${Math.floor(minutes / 60)}h ${minutes % 60}m`;
}

/**
 * The line that makes bash on a server report results and folders, for as long as that shell runs. It
 * changes no files: it also takes itself out of the history, and then off the screen.
 */
export function bashSetup(promptWidth: number, columns: number): string {
  const report = String.raw`printf "\033]133;D;%s\007\033]7;file://%s%s\007" "$?" "$HOSTNAME" "\${PWD//\%/%25}"`.replace("\\$", "$");
  const line = (rows: number) =>
    ` PROMPT_COMMAND='${report}'"\${PROMPT_COMMAND:+;$PROMPT_COMMAND}";` +
    ` read -r _nex_n _nex_h <<<"$(HISTTIMEFORMAT= history 1)";` +
    ` [[ $_nex_h == *_nex_h* ]] && history -d "\${_nex_n%\\*}"; unset _nex_n _nex_h;` +
    String.raw` printf '\033[%sA\r\033[J' ${rows}`;
  let rows = 1;
  const needed = () => Math.floor((promptWidth + line(rows).length) / columns) + 1;
  while (needed() > rows) rows = needed();
  return line(rows);
}
