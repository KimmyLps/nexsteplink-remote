// The page that moves everything to another computer: names of its sections and what is left to do.
import type { BackupClash } from "../ipc/bindings/BackupClash";
import type { BackupSection } from "../ipc/bindings/BackupSection";
import type { BackupTodo } from "../ipc/bindings/BackupTodo";
import type { ClashField } from "../ipc/bindings/ClashField";

type Text = (thai: string, english: string) => string;

export const BACKUP_SECTIONS: BackupSection[] = ["servers", "releases", "ranchers", "vpns", "snippets", "tunnels", "watch", "hosts", "look"];

export function sectionText(section: BackupSection, t: Text): { name: string; detail: string } {
  switch (section) {
    case "servers":
      return {
        name: t("เซิร์ฟเวอร์ กลุ่ม และแท็ก", "Servers, groups and tags"),
        detail: t("รวมเครื่องกลางและคำสั่งที่รันเองตอนเชื่อมต่อ", "With jump servers and commands on connect"),
      };
    case "releases":
      return { name: t("ขั้นตอนออกเวอร์ชัน", "Release setups"), detail: t("ทุก app และทุกสภาพแวดล้อม", "Every app and environment") };
    case "ranchers":
      return {
        name: "Rancher",
        detail: t("ที่อยู่ และการระบุว่า namespace ไหนเป็น Production", "Address, and which namespaces are Production"),
      };
    case "vpns":
      return {
        name: t("VPN และปลายทางของโปรแกรมอื่น", "VPNs and destinations for other programs"),
        detail: t("ไม่มีไฟล์ คีย์ และรหัสผ่าน ต้องใส่ใหม่ในเครื่องใหม่", "Without files, keys and passwords. Enter them again on the new computer"),
      };
    case "snippets":
      return { name: t("คำสั่งที่บันทึก", "Snippets"), detail: t("พร้อมค่าเริ่มต้นของแต่ละช่อง", "With their default values") };
    case "tunnels":
      return { name: t("Tunnel และซิงก์โฟลเดอร์", "Tunnels and folder syncs"), detail: "" };
    case "watch":
      return {
        name: t("ชุด log และการแจ้งเตือน", "Log sets and notifications"),
        detail: t("ลิงก์และ token ของแชตไปด้วยเมื่อติ๊กรหัสผ่านด้านล่าง", "Chat links and tokens only go along with the passwords below"),
      };
    case "hosts":
      return {
        name: t("ลายนิ้วมือของเซิร์ฟเวอร์ที่เชื่อถือ", "Fingerprints of trusted servers"),
        detail: t("เครื่องใหม่จะตรวจตัวตนได้ทันที", "The new computer can verify servers right away"),
      };
    case "look":
      return { name: t("หน้าตาโปรแกรม", "Appearance"), detail: t("ธีม ฟอนต์ และ prompt", "Theme, font and prompt") };
  }
}

export function sectionCount(section: BackupSection, count: number, t: Text): string {
  const items = (thai: string, one: string, many = `${one}s`) => t(`${count} ${thai}`, `${count} ${count === 1 ? one : many}`);
  switch (section) {
    case "servers":
    case "hosts":
      return items("เครื่อง", section === "servers" ? "server" : "fingerprint");
    case "releases":
      return items("app", "app");
    case "ranchers":
      return items("ที่", "address", "addresses");
    case "snippets":
      return items("คำสั่ง", "snippet");
    case "look":
      return "";
    default:
      return items("รายการ", "item");
  }
}

export const MIN_PASSPHRASE = 12;

/** From 0 to 4, by the same rules as in Rust, which has the last word. */
export function passphraseStrength(text: string): number {
  const { length } = [...text];
  const words = text.trim().split(/\s+/).length;
  return [
    length >= MIN_PASSPHRASE,
    length >= 16,
    /[^\p{L}\p{N}]/u.test(text) || words >= 4,
    length >= 20 || (/[0-9]/.test(text) && /\p{L}/u.test(text)),
  ].filter(Boolean).length;
}

export function isStrongPassphrase(text: string): boolean {
  return [...text].length >= MIN_PASSPHRASE && passphraseStrength(text) >= 2;
}

export function clashName({ kind, name }: BackupClash, t: Text): string {
  switch (kind) {
    case "notify":
      return t("เรื่องที่แจ้งเตือนบนเครื่องนี้", "What this computer notifies about");
    case "look":
      return t("หน้าตาและการตั้งค่าเทอร์มินัล", "Appearance and terminal settings");
    case "mark":
      return `namespace ${name}`;
    case "vpn":
      return `VPN ${name}`;
    case "destination":
      return t(`ปลายทาง ${name}`, `Destination ${name}`);
    case "tunnel":
      return `tunnel ${name}`;
    case "sync":
      return t(`ซิงก์ ${name}`, `Sync ${name}`);
    case "logSet":
      return t(`ชุด log ${name}`, `Log set ${name}`);
    case "chat":
      return t(`แชต ${name}`, `Chat ${name}`);
    default:
      return name;
  }
}

export function fieldName(field: ClashField, t: Text): string {
  const names: Record<ClashField, string> = {
    address: t("ที่อยู่", "Address"),
    vpn: "VPN",
    jump: t("ผ่านเครื่อง", "Through"),
    signIn: t("เข้าด้วย", "Signs in with"),
    key: t("ไฟล์คีย์", "Key file"),
    environment: t("สภาพแวดล้อม", "Environment"),
    notes: t("บันทึก", "Notes"),
    commands: t("คำสั่งที่รันเองตอนเชื่อมต่อ", "Commands on connect"),
    command: t("คำสั่ง", "Command"),
    route: t("เส้นทาง", "Route"),
    folder: t("โฟลเดอร์", "Folder"),
    server: t("เซิร์ฟเวอร์", "Server"),
    runAs: t("ทำงานด้วย user", "Works as"),
    branch: "Branch",
    image: "Image",
    tagRule: t("วิธีตั้ง tag", "Tag rule"),
    steps: t("ขั้นตอน", "Steps"),
    environments: t("สภาพแวดล้อม", "Environments"),
  };
  return names[field];
}

/** What is left for the user after the import, one line each. */
export function todoLines(todo: BackupTodo, t: Text): string[] {
  const line = (names: string[], thai: (names: string) => string, english: (names: string) => string) => {
    if (!names.length) return [];
    const shown = names.slice(0, 4).join(", ");
    const more = names.length - 4;
    const text = more > 0 ? t(`${shown} และอีก ${more}`, `${shown} and ${more} more`) : shown;
    return [t(thai(text), english(text))];
  };
  return [
    ...line(
      todo.keys,
      (names) => `ไฟล์คีย์ SSH ของ ${names} ไม่อยู่ในเครื่องนี้ คัดลอกมาเอง หรือเลือกคีย์ใหม่ในหน้าแก้ไขเซิร์ฟเวอร์`,
      (names) => `The SSH key of ${names} is not on this computer. Copy it yourself, or choose another one when you edit the server.`,
    ),
    ...line(
      todo.passwords,
      (names) => `รหัสผ่านของ ${names} จะถามตอนเชื่อมต่อครั้งแรก`,
      (names) => `The password of ${names} is asked on the first connection.`,
    ),
    ...line(
      todo.tokens,
      (names) => `token ของ Rancher ${names} ต้องใส่ใหม่`,
      (names) => `The token of Rancher ${names} has to be entered again.`,
    ),
    ...line(
      todo.vpns,
      (names) => `VPN ${names} ต้องใส่ไฟล์หรือ pre-shared key ใหม่ก่อนเปิด`,
      (names) => `The VPN ${names} needs its file or pre-shared key again before it turns on.`,
    ),
    ...line(
      todo.withoutVpn,
      (names) => `VPN ที่ ${names} ใช้ไม่มีทั้งในไฟล์และในเครื่องนี้ เลือกใหม่ก่อนเชื่อมต่อ`,
      (names) => `The VPN of ${names} is neither in the file nor here. Pick one before you connect.`,
    ),
    ...line(
      todo.chats,
      (names) => `แชต ${names} ต้องใส่ลิงก์หรือ token ใหม่ก่อนจะแจ้งได้`,
      (names) => `The chat ${names} needs its link or token again before it hears anything.`,
    ),
    ...line(
      todo.reviews,
      (names) => `คำสั่งของ ${names} จะให้คุณตรวจก่อนรันครั้งแรก`,
      (names) => `You check the commands of ${names} before their first run.`,
    ),
    ...line(
      todo.commands,
      (names) => `${names} มีคำสั่งที่รันเองเมื่อเปิดเทอร์มินัล ดูได้ในหน้าเซิร์ฟเวอร์`,
      (names) => `${names} runs commands by itself when a terminal opens. See them on the Servers page.`,
    ),
    ...line(
      todo.folders,
      (names) => `โฟลเดอร์ในเครื่องของซิงก์ ${names} ไม่มีในเครื่องนี้ เลือกใหม่ก่อนซิงก์`,
      (names) => `The folder of the sync ${names} is not on this computer. Choose it again before syncing.`,
    ),
    ...line(
      todo.skipped,
      (names) => `ไม่ได้นำ ${names} เข้ามา เพราะเซิร์ฟเวอร์หรือ Rancher ที่ใช้ไม่มีทั้งในไฟล์และในเครื่องนี้`,
      (names) => `${names} is left out, because a server or Rancher it uses is neither in the file nor here.`,
    ),
    ...line(
      todo.hosts,
      (names) => `ลายนิ้วมือของ ${names} ในไฟล์ไม่ตรงกับในเครื่องนี้ ใช้ของเครื่องนี้ต่อ`,
      (names) => `The file has another fingerprint for ${names}. The one on this computer stays.`,
    ),
  ];
}
