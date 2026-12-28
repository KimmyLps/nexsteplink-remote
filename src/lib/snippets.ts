const VARIABLE = /\$\{(\w+)\}/g;

/** Names in `${name}` form, in order. Write shell variables as `$NAME` to leave them alone. */
export function variablesIn(command: string): string[] {
  return [...new Set([...command.matchAll(VARIABLE)].map((match) => match[1]!))];
}

export function fillVariables(command: string, values: Record<string, string>): string {
  return command.replace(VARIABLE, (whole, name: string) => values[name] || whole);
}

export function isMissingValues(command: string, values: Record<string, string>): boolean {
  return variablesIn(command).some((name) => !values[name]);
}
