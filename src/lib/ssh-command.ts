export interface SshTarget {
  host: string;
  user?: string;
  port?: string;
  usesKey: boolean;
  /** The host of the last jump server, the one that reaches this server. */
  jump?: string;
}

/** Reads `ssh user@host -p 22 -i key`, `ssh://user@host:22` or plain `user@host:22`. */
export function parseSshCommand(text: string): SshTarget | null {
  const words = text.trim().replace(/^ssh\s+/, "").split(/\s+/);
  let target = "";
  let port: string | undefined;
  let user: string | undefined;
  let usesKey = false;
  let jump: string | undefined;
  for (let i = 0; i < words.length; i++) {
    const word = words[i]!;
    const option = /^-([pliJ])(.*)$/.exec(word);
    if (option) {
      const value = option[2] || words[++i] || "";
      if (option[1] === "p") port = value;
      if (option[1] === "l") user = value;
      if (option[1] === "i") usesKey = true;
      if (option[1] === "J") jump = /(?:@|^)(\[[^\]]+\]|[^:@]+)(?::\d+)?$/.exec(value.split(",").pop()!)?.[1];
    } else if (/^-[bcDEeFILmOoQRSWw]$/.test(word)) {
      i++; // An option whose value would otherwise look like the host.
    } else if (!word.startsWith("-") && !target) {
      target = word;
    }
  }
  const match = /^(?:ssh:\/\/)?(?:([^@\s]+)@)?(\[[0-9a-fA-F:%.\w]+\]|[^:@/\s]+)(?::(\d+))?\/?$/.exec(target);
  if (!match) return null;
  port ??= match[3];
  return {
    host: match[2]!,
    user: user ?? match[1],
    port: port && /^\d{1,5}$/.test(port) ? port : undefined,
    usesKey,
    jump,
  };
}

export function suggestName(host: string): string {
  return /^[\d[]/.test(host) ? host : host.split(".")[0]!;
}
