// The terminal takes most of the page's code, so it is loaded when the first one opens. This is what the rest
// of the app needs before that.
type Terminals = (typeof import("./terminals"))["terminals"];

/** How terminals reach the app: focus changes, and shortcuts the shell must not see. */
export const hooks = {
  onFocus: (() => {}) as (paneId: string) => void,
  onAppKey: (() => false) as (event: KeyboardEvent) => boolean,
};

let loaded: Terminals | null = null;

/** Nothing until a terminal has been opened. */
export function openTerminals(): Terminals | null {
  return loaded;
}

export async function loadTerminals(): Promise<Terminals> {
  loaded ??= (await import("./terminals")).terminals;
  return loaded;
}
