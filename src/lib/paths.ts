export function joinPath(folder: string, name: string): string {
  return folder.endsWith("/") ? folder + name : `${folder}/${name}`;
}

export function parentPath(path: string): string {
  return path.slice(0, path.lastIndexOf("/")) || "/";
}

export function baseName(path: string): string {
  return path.split(/[\\/]/).pop() ?? path;
}

/** The folder in an OSC 7 report such as `file://host/var/www`, if it is a usable one. */
export function folderFromReport(report: string): string | null {
  const match = /^file:\/\/[^/]*(\/.*)$/.exec(report);
  if (!match) return null;
  try {
    const path = decodeURIComponent(match[1]!);
     
    return path.length <= 4096 && !/[\u0000-\u001f\u007f]/.test(path) ? path : null;
  } catch {
    return null;
  }
}
