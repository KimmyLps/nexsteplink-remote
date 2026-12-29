import { ipc } from "../ipc/client";
import { attempt } from "./errors";
import { get, say, set, tr } from "./store";

/** The app can stay open for days. */
const CHECK_MS = 6 * 60 * 60 * 1000;

/** Looks for a newer version now and a few times a day, until there is one. */
export function watchForUpdates(): void {
  const check = async () => {
    // Being offline is no reason to bother anyone. The next check asks again.
    const hasUpdate = await ipc.hasUpdate().catch(() => false);
    if (hasUpdate) set({ hasUpdate });
    else setTimeout(() => void check(), CHECK_MS);
  };
  if (!get().hasUpdate) void check();
}

export function openUpdate(): void {
  void attempt(async () => {
    await ipc.openUpdate();
    say(
      tr(
        "กดอัปเดตใน Microsoft Store การเชื่อมต่อที่เปิดอยู่จะปิดเมื่อเริ่มติดตั้ง",
        "Press Update in the Microsoft Store. Open connections close when it installs.",
      ),
    );
  });
}
