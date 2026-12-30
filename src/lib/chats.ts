// The chat services a team can be told in: how to get a token or link, and what one looks like. The checks
// here only say early what `src-tauri/src/domain/notify.rs` would refuse.
import type { ChatService } from "../ipc/bindings/ChatService";
import type { NoteKind } from "../ipc/bindings/NoteKind";

type Text = (thai: string, english: string) => string;

export const NOTE_KINDS: NoteKind[] = ["built", "ask", "done", "fail", "sick", "disk", "drop"];
/** What a new chat hears of. The rest is mostly for whoever is at the computer. */
export const CHAT_KINDS: NoteKind[] = ["ask", "done", "fail", "sick"];
export const CHAT_SERVICES: ChatService[] = ["line", "teams", "slack", "discord", "telegram"];

export const CHAT_NAMES: Record<ChatService, string> = {
  line: "LINE",
  teams: "Microsoft Teams",
  slack: "Slack",
  discord: "Discord",
  telegram: "Telegram",
};

export const SECRET_EXAMPLES: Record<ChatService, string> = {
  line: "eyJhbGciOi…",
  teams: "https://…powerplatform.com/…",
  slack: "https://hooks.slack.com/services/…",
  discord: "https://discord.com/api/webhooks/…",
  telegram: "123456:ABC-…",
};

export function secretName(service: ChatService, t: Text): string {
  if (service === "line") return "Channel access token";
  if (service === "telegram") return "Bot token";
  return t("ลิงก์ webhook", "Webhook link");
}

export function chatSteps(service: ChatService, t: Text): string[] {
  return {
    line: [
      t("สร้างบัญชี LINE Official Account ของทีม แล้วเปิดใช้ Messaging API", "Create a LINE Official Account for the team and turn on the Messaging API"),
      t("ให้ทุกคนที่ต้องได้ข้อความเพิ่มบัญชีนี้เป็นเพื่อน", "Have everyone who should get messages add it as a friend"),
      t("ใน LINE Developers เปิดแท็บ Messaging API แล้วคัดลอก channel access token", "In LINE Developers, open the Messaging API tab and copy the channel access token"),
    ],
    teams: [
      t("ใน Teams เปิด Workflows จากเมนูของช่องที่ต้องการ", "In Teams, open Workflows from the menu of the channel you want"),
      t("เลือก Send webhook alerts to a channel แล้วเลือกทีมกับช่อง", "Choose Send webhook alerts to a channel, then the team and channel"),
      t("กด Save แล้วคัดลอกลิงก์ที่ได้มาวาง", "Press Save, then copy the link it gives you and paste it"),
    ],
    slack: [
      t("สร้าง Slack app แล้วเปิด Incoming Webhooks", "Create a Slack app and turn on Incoming Webhooks"),
      t("กด Add New Webhook to Workspace แล้วเลือกช่อง", "Press Add New Webhook to Workspace and pick the channel"),
      t("คัดลอกลิงก์ที่ได้มาวาง หนึ่งลิงก์ใช้ได้หนึ่งช่อง", "Copy the link and paste it. One link serves one channel"),
    ],
    discord: [
      t("เปิด Server Settings แล้วไปที่ Integrations", "Open Server Settings and go to Integrations"),
      t("กด Create Webhook แล้วเลือกช่อง", "Press Create Webhook and choose the channel"),
      t("กด Copy Webhook URL แล้ววาง", "Press Copy Webhook URL and paste it"),
    ],
    telegram: [
      t("คุยกับ @BotFather เพื่อสร้าง bot แล้วคัดลอก token", "Talk to @BotFather to create a bot and copy its token"),
      t("เพิ่ม bot เข้ากลุ่มของทีม", "Add the bot to your team’s group"),
      t("ส่ง /start@ชื่อบอต ในกลุ่ม แล้วกดหากลุ่มที่นี่", "Send /start@your_bot in the group, then press Find groups here"),
    ],
  }[service];
}

/** What is wrong with a token or link, or `null`. */
export function secretProblem(service: ChatService, text: string, t: Text): string | null {
  const value = text.trim();
  if (!value) return t("ใส่ช่องนี้ก่อน", "Fill this in first");
  switch (service) {
    case "slack":
      if (/^https:\/\/hooks\.slack(-gov)?\.com\/services\/\S+$/.test(value)) return null;
      return t(
        "ไม่ใช่ลิงก์ webhook ของ Slack ต้องขึ้นต้นด้วย https://hooks.slack.com/services/",
        "Not a Slack webhook link. It starts with https://hooks.slack.com/services/",
      );
    case "discord":
      if (/^https:\/\/(\w+\.)?discord(app)?\.com\/api\/webhooks\/\S+$/.test(value)) return null;
      return t(
        "ไม่ใช่ลิงก์ webhook ของ Discord ต้องขึ้นต้นด้วย https://discord.com/api/webhooks/",
        "Not a Discord webhook link. It starts with https://discord.com/api/webhooks/",
      );
    case "teams":
      if (/^https:\/\/[^/]*(webhook|outlook)\.office\.com(:443)?\//.test(value)) return oldTeamsLink(t);
      if (/^https:\/\/[\w.-]+\.(logic\.azure\.(com|us)|powerplatform\.com|powerplatform\.microsoft\.us)(:443)?\/\S+$/.test(value)) return null;
      return t(
        "ไม่ใช่ลิงก์จาก Workflows ของ Teams คัดลอกลิงก์ทั้งเส้นที่ขึ้นต้นด้วย https://",
        "Not a link from Teams Workflows. Paste the whole link, starting with https://",
      );
    case "telegram":
      if (/^\d+:[\w-]{20,}$/.test(value)) return null;
      return t("token ของ bot มีรูปแบบ ตัวเลข:ตัวอักษร คัดลอกมาให้ครบ", "A bot token looks like digits:letters. Copy all of it.");
    case "line":
      if (/^[!-~]{20,}$/.test(value)) return null;
      return t("token นี้สั้นเกินไปหรือมีช่องว่าง คัดลอกมาให้ครบ", "This token is too short or has spaces. Copy all of it.");
  }
}

function oldTeamsLink(t: Text): string {
  return t(
    "ลิงก์แบบเก่าของ Teams เลิกใช้ไปแล้วเมื่อพฤษภาคม 2026 สร้างใหม่จาก Workflows",
    "This is the old kind of Teams link, which stopped working in May 2026. Create a new one from Workflows.",
  );
}

export function isLineGroup(id: string): boolean {
  return /^C[0-9a-f]{32}$/i.test(id.trim());
}

/** The names of the events, and when each is told. */
export function noteTexts(kind: NoteKind, diskLimit: number, t: Text): { name: string; detail: string } {
  const both = (name: string, detail: string) => ({ name, detail });
  return {
    built: both(t("Build เสร็จ", "Build finished"), t("image ขึ้น registry แล้ว", "The image is in the registry")),
    ask: both(t("รอคุณตอบ", "Waiting for you"), t("ก่อนเปลี่ยน Production หรือมีคำถามระหว่างทำ", "Before Production changes, or a question during a run")),
    done: both(t("ออกเวอร์ชันครบแล้ว", "Release finished"), t("รวมถึงย้อนกลับเสร็จ", "Also when going back has finished")),
    fail: both(t("ออกเวอร์ชันไม่สำเร็จ", "Release stopped"), t("คำสั่งไม่ผ่าน หรือเวอร์ชันใหม่เปิดไม่ขึ้น", "A command failed or the new version does not start")),
    sick: both(t("pod ล้มหลัง deploy", "A pod falls over after a deploy"), t("ระหว่างที่โปรแกรมเฝ้าดูให้", "While the app is watching")),
    disk: both(
      t("ดิสก์ใกล้เต็ม", "Disk nearly full"),
      t(`ใช้เกิน ${diskLimit}% เฉพาะเครื่องที่เปิดดูสถานะอยู่`, `Over ${diskLimit}% used, only servers you are monitoring`),
    ),
    drop: both(t("เซิร์ฟเวอร์หลุด", "Server dropped"), t("ต่อใหม่ไม่ได้ภายใน 1 นาที", "Could not reconnect within a minute")),
  }[kind];
}
