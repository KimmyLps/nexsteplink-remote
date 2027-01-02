// What the VPN screens work out by themselves: names, which VPN leads to a server, and what a file is missing.
import type { IkeSettings } from "../ipc/bindings/IkeSettings";
import type { ProfileProblem } from "../ipc/bindings/ProfileProblem";
import type { ServerView } from "../ipc/bindings/ServerView";
import type { VpnAuth } from "../ipc/bindings/VpnAuth";
import type { VpnKind } from "../ipc/bindings/VpnKind";
import type { VpnState } from "../ipc/bindings/VpnState";
import type { VpnStep } from "../ipc/bindings/VpnStep";
import { wayTo } from "./jumps";

type Text = (thai: string, english: string) => string;

export const VPN_KINDS: Record<VpnKind, string> = {
  wireguard: "WireGuard",
  openvpn: "OpenVPN",
  forti_ssl: "FortiGate SSL VPN",
  forti_ipsec: "FortiGate IPsec",
};
export const VPN_STEPS: VpnStep[] = ["findGateway", "verify", "signIn", "getAddress"];

export function hasProfile(kind: VpnKind): boolean {
  return kind === "wireguard" || kind === "openvpn";
}

export function authText(auth: VpnAuth, t: Text): string {
  switch (auth) {
    case "key":
      return t("คีย์ในไฟล์", "Key from the file");
    case "password":
      return t("รหัสผ่าน", "Password");
    case "code":
      return t("รหัสผ่านและ OTP", "Password and code");
    case "sso":
      return "SSO";
  }
}

/** Only the first machine on the way is reached from here, so only its VPN counts. */
export function vpnTo(servers: Pick<ServerView, "id" | "jumpServerId" | "vpnId">[], serverId: string | null): string | null {
  return wayTo(servers, serverId)[0]?.vpnId ?? null;
}

export type VpnLook = VpnState["kind"];

export function isVpnUp(look: VpnLook): boolean {
  return look === "starting" || look === "asking" || look === "on" || look === "retrying";
}

/** An address range that several VPNs lead to, which people expect to be a problem. */
export function sharedNetwork(vpns: { name: string; networks: string[] }[]): { network: string; names: string[] } | null {
  for (const network of vpns.flatMap(({ networks }) => networks)) {
    if (network.endsWith("/0")) continue;
    const names = vpns.filter(({ networks }) => networks.includes(network)).map(({ name }) => name);
    if (names.length > 1) return { network, names };
  }
  return null;
}

/** In this mode the gateway sends, before anything is encrypted, what the shared key can be guessed from. */
export function isGuessable(ike: IkeSettings | null): boolean {
  return ike?.version === "v1" && ike.mode === "aggressive";
}

export function duration(ms: number, t: Text): string {
  const seconds = Math.max(0, Math.floor(ms / 1000));
  const minutes = Math.floor(seconds / 60);
  const hours = Math.floor(minutes / 60);
  if (hours) return t(`${hours} ชม. ${minutes % 60} นาที`, `${hours} h ${minutes % 60} min`);
  return minutes ? t(`${minutes} นาที`, `${minutes} min`) : t(`${seconds} วินาที`, `${seconds} s`);
}

export function problemText({ kind, names }: ProfileProblem, t: Text): string {
  const all = names.join(", ");
  switch (kind) {
    case "empty":
      return t("เลือกไฟล์หรือวางข้อความในไฟล์ก่อน", "Choose the file or paste its text first");
    case "is_openvpn":
      return t("ไฟล์นี้เป็นของ OpenVPN เปลี่ยนชนิดเป็น OpenVPN ด้านบน", "This is an OpenVPN file. Switch the type to OpenVPN above.");
    case "is_wireguard":
      return t("ไฟล์นี้เป็นของ WireGuard เปลี่ยนชนิดเป็น WireGuard ด้านบน", "This is a WireGuard file. Switch the type to WireGuard above.");
    case "unreadable":
      return t("อ่านไฟล์นี้ไม่ได้ ตรวจว่าเป็นไฟล์จากผู้ดูแล VPN ทั้งไฟล์", "This file can't be read. Check that it is the whole file from your VPN admin.");
    case "missing":
      return t(`ไฟล์นี้ยังขาด ${all} ขอไฟล์ที่ครบจากผู้ดูแล VPN`, `This file has no ${all}. Ask the VPN admin for a complete one.`);
    case "wrong":
      return t(`ค่าของ ${all} ในไฟล์นี้ไม่ถูกต้อง ขอไฟล์ใหม่จากผู้ดูแล VPN`, `The value of ${all} in this file is not right. Ask the VPN admin for a new one.`);
    case "ipv6_only":
      return t("ไฟล์นี้ใช้เฉพาะ IPv6 ซึ่งโปรแกรมยังไม่รองรับใน VPN", "This file uses IPv6 only, which the app does not support inside a VPN yet.");
    case "no_remote":
      return t("ไม่พบบรรทัด remote ที่บอกที่อยู่ของ gateway", "No remote line, so the gateway address is missing.");
    case "tap":
      return t(
        "ไฟล์นี้ใช้โหมด tap ซึ่งต้องลงไดรเวอร์ในเครื่อง โปรแกรมนี้รองรับเฉพาะ tun ขอไฟล์แบบ tun จากผู้ดูแล",
        "This file uses tap mode, which needs a driver on your computer. The app supports tun only. Ask the admin for a tun file.",
      );
    case "needs_file":
      return t(
        `ไฟล์นี้อ้างถึงไฟล์อื่น (${all}) ขอไฟล์ .ovpn แบบที่รวมคีย์และใบรับรองไว้ในตัว`,
        `This file points to other files (${all}). Ask for an .ovpn file with the keys and certificates inside.`,
      );
    case "encrypted_key":
      return t("คีย์ในไฟล์นี้ล็อกด้วยรหัส ซึ่งโปรแกรมยังไม่รองรับ ขอไฟล์ที่คีย์ไม่ล็อก", "The key in this file is locked with a passphrase, which the app does not support yet. Ask for a file with an unlocked key.");
    case "static_key":
      return t("ไฟล์นี้ใช้คีย์เดียวร่วมกันสองฝั่ง ซึ่ง OpenVPN เลิกใช้แล้ว ขอไฟล์แบบใบรับรอง", "This file uses one static key for both sides, which OpenVPN has dropped. Ask for one with certificates.");
    case "unsupported":
      return t(`ไฟล์นี้ใช้ ${all} ซึ่งโปรแกรมยังไม่รองรับ`, `This file uses ${all}, which the app does not support yet.`);
  }
}
