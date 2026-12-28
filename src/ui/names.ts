import type { AuthMethod } from "../ipc/bindings/AuthMethod";
import type { ServerActivity } from "../lib/activity";
import { tr } from "../state/store";

export function authName(method: AuthMethod): string {
  switch (method) {
    case "password":
      return tr("รหัสผ่าน", "Password");
    case "private_key":
      return tr("คีย์ SSH", "SSH key");
    case "agent":
      return "SSH agent";
    case "keyboard_interactive":
      return tr("ถามตอบ (OTP)", "Prompts (OTP)");
  }
}

export function activityText(activity: ServerActivity | undefined): string {
  if (!activity) return tr("ยังไม่มีประวัติการเชื่อมต่อ", "No connections yet");
  const { connected, failed } = activity;
  return tr(`สำเร็จ ${connected} ครั้ง ไม่สำเร็จ ${failed} ครั้ง`, `${connected} connected, ${failed} failed`);
}
