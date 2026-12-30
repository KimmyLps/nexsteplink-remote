import { set } from "./store";

export function openRound(): void {
  set({ screen: "release" });
}
