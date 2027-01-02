import type { AppError } from "../ipc/bindings/AppError";
import type { ErrorCode } from "../ipc/bindings/ErrorCode";
import { asAppError } from "../ipc/client";
import { get, say } from "./store";

const THAI: Record<ErrorCode, string> = {
  VALIDATION_FAILED: "ข้อมูลที่กรอกยังไม่ถูกต้อง",
  NOT_FOUND: "ไม่พบรายการนี้แล้ว",
  CONFLICT: "มีชื่อนี้อยู่แล้ว หรือรายการนี้ยังถูกใช้อยู่",
  LIMIT_REACHED: "ถึงจำนวนสูงสุดที่เปิดพร้อมกันได้แล้ว ปิดบางรายการแล้วลองใหม่",
  CANCELLED: "ยกเลิกแล้ว",
  SHUTTING_DOWN: "Nex Remote กำลังปิด",
  INTERNAL: "เกิดข้อผิดพลาดในโปรแกรม ลองอีกครั้ง",
  SSH_DNS_FAILED: "หาเซิร์ฟเวอร์ชื่อนี้ไม่พบ ตรวจชื่อโฮสต์และเครือข่ายหรือ VPN",
  SSH_TIMEOUT: "เซิร์ฟเวอร์ไม่ตอบภายในเวลาที่กำหนด",
  SSH_JUMP_REFUSED: "เครื่องกลางไม่ยอมส่งต่อไปที่เซิร์ฟเวอร์นี้",
  SSH_UNREACHABLE: "เซิร์ฟเวอร์ปฏิเสธการเชื่อมต่อ หรือเข้าถึงพอร์ตนี้ไม่ได้",
  SSH_HOST_KEY_UNKNOWN: "ยังไม่รู้จักเซิร์ฟเวอร์นี้",
  SSH_HOST_KEY_CHANGED: "ตัวตนของเซิร์ฟเวอร์เปลี่ยนไป",
  SSH_HOST_KEY_REVOKED: "คุณยกเลิกคีย์ของเซิร์ฟเวอร์นี้ไว้",
  SSH_CREDENTIAL_REQUIRED: "ต้องใส่รหัสก่อนเชื่อมต่อ",
  SSH_AUTH_FAILED: "เซิร์ฟเวอร์ไม่รับชื่อผู้ใช้ รหัสผ่าน หรือคีย์นี้",
  SSH_KEY_UNREADABLE: "เปิดไฟล์คีย์ SSH ไม่ได้ เลือกไฟล์ใหม่ในหน้าแก้ไขเซิร์ฟเวอร์",
  SSH_AGENT_UNAVAILABLE: "ไม่พบ SSH agent บนเครื่องนี้ หรือ agent ยังไม่มีคีย์",
  SSH_PROTOCOL: "คุยกับเซิร์ฟเวอร์ไม่เข้าใจกัน เซิร์ฟเวอร์อาจไม่รองรับวิธีเข้ารหัสที่ปลอดภัย",
  SSH_CONNECTION_LOST: "การเชื่อมต่อหลุด",
  SFTP_PERMISSION_DENIED: "คุณไม่มีสิทธิ์ใช้ไฟล์หรือโฟลเดอร์นี้บนเซิร์ฟเวอร์",
  SFTP_NOT_FOUND: "ไม่พบไฟล์หรือโฟลเดอร์นี้บนเซิร์ฟเวอร์แล้ว",
  SFTP_UNAVAILABLE: "เซิร์ฟเวอร์นี้ไม่ได้เปิดให้ใช้ไฟล์ผ่าน SFTP",
  SFTP_FAILED: "เซิร์ฟเวอร์ทำรายการนี้กับไฟล์ไม่สำเร็จ ลบได้เฉพาะโฟลเดอร์ว่าง",
  EDIT_TOO_BIG: "ไฟล์นี้ใหญ่เกินไป ในโปรแกรมแก้ได้ไม่เกิน 2 MB",
  EDIT_NOT_TEXT: "ไฟล์นี้ไม่ใช่ข้อความแบบ UTF-8",
  EDIT_NEEDS_ROOT: "ไฟล์นี้อ่านได้เฉพาะ root",
  EDIT_FAILED: "เซิร์ฟเวอร์เขียนไฟล์นี้ไม่สำเร็จ ดิสก์อาจเต็มหรือเปิดให้อ่านอย่างเดียว",
  SUDO_PASSWORD_NEEDED: "ใส่รหัสผ่านสำหรับ sudo ก่อน",
  SUDO_PASSWORD_WRONG: "รหัสไม่ถูกต้อง ไฟล์ยังไม่ถูกเปลี่ยน",
  SUDO_REFUSED: "บัญชีนี้ใช้ sudo บนเซิร์ฟเวอร์นี้ไม่ได้",
  NGINX_FAILED: "nginx ทำรายการนี้ไม่สำเร็จ",
  TRANSFER_INTERRUPTED: "การโอนถูกขัดจังหวะ โอนใหม่อีกครั้ง",
  TRANSFER_INCOMPLETE: "ไฟล์ปลายทางไม่สมบูรณ์ โอนใหม่อีกครั้ง",
  LOCAL_FILE_FAILED: "อ่านหรือเขียนไฟล์บนเครื่องนี้ไม่ได้ ตรวจสิทธิ์และพื้นที่ว่าง",
  MONITORING_UNSUPPORTED: "ดูสถานะเครื่องได้เฉพาะเซิร์ฟเวอร์ Linux",
  DOCKER_FAILED: "Docker ทำรายการนี้ไม่สำเร็จ",
  TUNNEL_PORT_IN_USE: "พอร์ตนี้ถูกใช้อยู่แล้ว เลือกพอร์ตอื่น",
  TUNNEL_REFUSED: "ไปไม่ถึงปลายทางของ tunnel ตรวจชื่อโฮสต์และพอร์ต",
  TUNNEL_FORBIDDEN: "เซิร์ฟเวอร์นี้ตั้งค่าไม่ให้ทำ tunnel",
  SYNC_CHANGED: "ไฟล์นี้เปลี่ยนไปหลังจากเทียบโฟลเดอร์ เทียบใหม่อีกครั้ง",
  RANCHER_UNREACHABLE: "ติดต่อ Rancher ไม่ได้ ตรวจที่อยู่ และดูว่าต้องต่อ VPN หรือไม่",
  RANCHER_CERTIFICATE: "ใบรับรองของ Rancher ไม่ใช่ใบที่เครื่องนี้เชื่อถือ",
  RANCHER_TOKEN_REJECTED: "Rancher ไม่รับ token นี้ อาจคัดลอกมาไม่ครบ หมดอายุ หรือถูกลบไปแล้ว",
  RANCHER_TOKEN_REQUIRED: "ใส่ token ของ Rancher ก่อน",
  RANCHER_FORBIDDEN: "บัญชี Rancher ของคุณไม่มีสิทธิ์ทำรายการนี้",
  RANCHER_CHANGED: "มีคนเปลี่ยน workload นี้ไปแล้วระหว่างนั้น ดูเวอร์ชันล่าสุดก่อนแล้วลองอีกครั้ง",
  RANCHER_FAILED: "Rancher ทำรายการนี้ไม่สำเร็จ",
  RELEASE_DIRTY: "โฟลเดอร์โค้ดมีไฟล์ที่แก้ค้างอยู่",
  RELEASE_COMMAND_FAILED: "คำสั่งจบด้วยข้อผิดพลาด",
  RELEASE_TAG_EXISTS: "tag นี้มีอยู่ใน registry แล้ว",
  RELEASE_TAG_USED: "tag นี้เคยใช้แล้ว ใช้ tag ใหม่เพื่อให้ย้อนกลับมาที่ของเดิมได้",
  RELEASE_IMAGE_MISSING: "ไม่พบ image นี้ใน registry",
  RELEASE_UNCHECKED: "ถาม registry ไม่ได้ว่ามี tag นี้อยู่แล้วหรือไม่",
  RELEASE_ROLLOUT_FAILED: "เวอร์ชันใหม่เปิดไม่ขึ้น",
  RELEASE_SWITCH_FAILED: "เข้าเป็น user ที่ใช้ทำงานไม่ได้",
  RELEASE_LOGIN_NEEDED: "ใส่รหัสผ่านของเครื่อง build ก่อน",
  RELEASE_FOLDER_BUSY: "มีการออกเวอร์ชันอื่นกำลังใช้โฟลเดอร์นี้อยู่ รอให้รอบนั้นจบก่อน",
  RELEASE_REVIEW_NEEDED: "ขั้นตอนชุดนี้มาจากไฟล์สำรอง ตรวจคำสั่งก่อนรันครั้งแรก",
  POD_SHELL_MISSING: "container นี้ไม่มี shell ให้เปิด",
  POD_NOT_RUNNING: "pod นี้ยังไม่ทำงาน จึงเปิด shell ไม่ได้",
  POD_GONE: "pod นี้ถูกลบหรือถูกแทนที่แล้ว",
  IMPORT_UNREADABLE: "โปรแกรมอ่านไฟล์นี้ไม่ได้ เพราะไม่ใช่ไฟล์ชนิดที่รองรับ",
  CHAT_REFUSED: "token หรือลิงก์ของแชตนี้ใช้ไม่ได้แล้ว สร้างใหม่แล้วใส่ในหน้าการแจ้งเตือน",
  CHAT_PLACE_MISSING: "ไม่พบกลุ่มหรือช่องนี้ ตรวจว่าบัญชีหรือ bot ยังอยู่ในกลุ่ม",
  CHAT_LIMIT: "แชตนี้ไม่รับข้อความเพิ่มแล้วในตอนนี้ อาจครบโควตาหรือส่งถี่เกินไป",
  CHAT_UNREACHABLE: "ติดต่อบริการแชตไม่ได้ ตรวจอินเทอร์เน็ต",
  CHAT_BOT_BUSY: "มีโปรแกรมอื่นรับข้อความของ bot นี้อยู่แล้ว สร้าง bot ใหม่สำหรับ Nex Remote",
  CHAT_LINK_RETIRED: "ลิงก์แบบเก่าของ Teams เลิกใช้ไปแล้วเมื่อพฤษภาคม 2026 สร้างใหม่จาก Workflows",
  CHAT_FAILED: "บริการแชตไม่รับข้อความนี้",
  VPN_GONE: "VPN ที่ใช้ถูกลบไปแล้ว เลือก VPN ใหม่ หรือเลือกไม่ใช้",
  VPN_SIGN_IN_NEEDED: "VPN ปิดอยู่ เปิดก่อนแล้วลองอีกครั้ง",
  VPN_UNREACHABLE: "gateway ของ VPN ไม่ตอบกลับ",
  VPN_CERTIFICATE: "ใบรับรองของ gateway ไม่ใช่ใบที่เครื่องนี้หรือคุณเชื่อถือ",
  VPN_REFUSED: "gateway ของ VPN ไม่ให้บัญชีนี้เข้า",
  VPN_NO_SSL: "gateway นี้ไม่มี SSL VPN",
  VPN_EXPIRED: "VPN หมดเวลาเข้าระบบ ต้องเข้าระบบใหม่",
  VPN_KEY_MISSING: "ไฟล์หรือคีย์ของ VPN นี้ไม่อยู่ในเครื่องนี้ ใส่ใหม่ในหน้าแก้ไข VPN",
  VPN_SHARED_KEY: "pre-shared key ไม่ตรงกับของ gateway",
  VPN_PROPOSAL: "gateway กับโปรแกรมไม่มีวิธีเข้ารหัสที่ตรงกัน",
  VPN_CLIENT_REQUIRED: "gateway นี้รับเฉพาะ FortiClient ที่องค์กรดูแล ถามผู้ดูแล VPN",
  VPN_NO_ROUTE: "VPN นี้ไปไม่ถึงที่อยู่นี้",
  VPN_FAILED: "เปิด VPN ไม่สำเร็จ",
  DB_BUSY: "ฐานข้อมูลกำลังถูกใช้อยู่ ลองอีกครั้ง",
  DB_FAILED: "บันทึกข้อมูลไม่สำเร็จ",
  BACKUP_INVALID: "ไฟล์นี้ไม่ใช่ไฟล์สำรองของ Nex Remote หรือไฟล์เสียหาย",
  BACKUP_PASSPHRASE: "เปิดไฟล์ด้วยรหัสนี้ไม่ได้ ตรวจตัวพิมพ์เล็กใหญ่แล้วลองอีกครั้ง หรือไฟล์อาจเสียหาย",
  VAULT_ACCESS_DENIED: "ที่เก็บรหัสของระบบล็อกอยู่ ปลดล็อกแล้วลองใหม่",
  VAULT_UNAVAILABLE: "ที่เก็บรหัสของระบบใช้ไม่ได้ จึงไม่ได้บันทึกรหัส",
};

export function errorText({ code, message }: Pick<AppError, "code" | "message">): string {
  return get().settings.appearance.language === "th" ? (THAI[code] ?? message) : message;
}

/** Runs a user action and shows its failure, if any. Resolves to whether it worked. */
export async function attempt(action: () => Promise<unknown>): Promise<boolean> {
  try {
    await action();
    return true;
  } catch (error) {
    say(errorText(asAppError(error)));
    return false;
  }
}
