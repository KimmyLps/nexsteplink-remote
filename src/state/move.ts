// Moving everything to another computer. Rust holds the open file; this only shows it.
import type { BackupChoice } from "../ipc/bindings/BackupChoice";
import { ipc } from "../ipc/client";
import { loadAutomation } from "./automation";
import { refreshCatalog } from "./data";
import { attempt } from "./errors";
import { loadLogSets } from "./logs";
import { loadNotes } from "./notify";
import { loadRanchers } from "./rancher";
import { loadReleases } from "./release";
import { say, set, tr } from "./store";

async function reload(): Promise<void> {
  const [settings, snippets, hostKeys] = await Promise.all([ipc.loadSettings(), ipc.listSnippets(), ipc.listHostKeys()]);
  set({ settings, snippets, hostKeys });
  await Promise.all([refreshCatalog(), loadAutomation(), loadLogSets(), loadNotes(), loadRanchers(), loadReleases()]);
}

export async function importBackup(choices: Record<string, BackupChoice>): Promise<void> {
  await ipc.importMove(choices);
  await reload();
  say(tr("นำเข้าแล้ว", "Imported"), undoImport);
}

export function undoImport(): void {
  void attempt(async () => {
    await ipc.undoMove();
    await reload();
    say(tr("ย้อนกลับเป็นก่อนนำเข้าแล้ว", "Back to how it was before the import"));
  });
}
