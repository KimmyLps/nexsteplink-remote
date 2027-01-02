import type { HostTrustView } from "../ipc/bindings/HostTrustView";
import type { ServerView } from "../ipc/bindings/ServerView";
import { ipc } from "../ipc/client";
import { baseName } from "../lib/paths";
import { vpnTo } from "../lib/vpns";
import { vpnName } from "../state/vpns";
import { attempt } from "../state/errors";
import { checkVault } from "../state/sessions";
import { ask, say, set, tr, useStore, useText } from "../state/store";
import { authName } from "./names";

async function reloadKeys(): Promise<void> {
  set({ hostKeys: await ipc.listHostKeys() });
}

function revoke(key: HostTrustView, name: string): void {
  ask({
    title: tr(`ยกเลิกคีย์ของ ${name}`, `Revoke the key for ${name}`),
    detail: tr(
      "Nex Remote จะไม่ยอมเชื่อมต่อเซิร์ฟเวอร์ที่ใช้คีย์นี้อีก จนกว่าคุณจะลบออกจากรายการ ถ้าเซิร์ฟเวอร์เปลี่ยนไปใช้คีย์ใหม่ คุณจะต้องตรวจลายนิ้วมือและยืนยันเองตอนเชื่อมต่อ",
      "Nex Remote will refuse any server that uses this key until you remove it from the list. If the server now has a new key, you will check its fingerprint and confirm it when you connect.",
    ),
    confirm: tr("ยกเลิกคีย์", "Revoke"),
    cancel: tr("เก็บไว้", "Keep it"),
    dangerous: true,
    onConfirm: () =>
      void attempt(async () => {
        await ipc.revokeHostKey(key.id);
        await reloadKeys();
        say(tr("ยกเลิกคีย์แล้ว", "Key revoked"));
      }),
  });
}

function remove(key: HostTrustView): void {
  void attempt(async () => {
    await ipc.deleteHostKey(key.id);
    await reloadKeys();
    say(tr("ลบแล้ว จะถามให้ตรวจใหม่เมื่อเชื่อมต่อ", "Removed. You will verify it again when you connect."));
  });
}

export function CredentialsPage() {
  const t = useText();
  const { servers, hostKeys, vaultAvailable } = useStore();
  const saved = servers.filter((server) => server.hasCredential || server.identityPath);
  const nameOf = (key: HostTrustView) => {
    const isItsOwn = ({ id, hostname, port }: ServerView) =>
      hostname === key.hostname && port === key.port && vpnTo(servers, id) === key.vpnId;
    const names = servers.filter(isItsOwn).map(({ name }) => name).join(", ");
    if (names) return names;
    const place = `${key.hostname}:${key.port}`;
    return key.vpnId ? tr(`${place} ผ่าน VPN ${vpnName(key.vpnId)}`, `${place} through VPN ${vpnName(key.vpnId)}`) : place;
  };
  const retry = async () => {
    if (await checkVault()) say(t("ที่เก็บรหัสของระบบกลับมาใช้ได้แล้ว", "The system keychain is available again"));
    else say(t("ยังใช้ไม่ได้ ปลดล็อกที่เก็บรหัสของระบบก่อน", "Still unavailable. Unlock the system keychain first."));
  };
  return (
    <section className="page">
      <div className="col" style={{ gap: 4 }}>
        <h1>{t("รหัสและคีย์", "Credentials")}</h1>
        <p className="mut">
          {t(
            "รหัสผ่านอยู่ในที่เก็บรหัสของระบบปฏิบัติการ ส่วนไฟล์คีย์อยู่ที่เดิมบนเครื่องคุณ Nex Remote จำแค่ว่าเซิร์ฟเวอร์ไหนใช้รายการใด",
            "Passwords live in your operating system's keychain and key files stay where they are. Nex Remote only remembers which server uses which.",
          )}
        </p>
      </div>
      {!vaultAvailable && (
        <div className="box row" style={{ gap: 14, flexWrap: "wrap", borderColor: "var(--c-y)" }}>
          <div className="grow" style={{ minWidth: 240 }}>
            <h2>{t("ที่เก็บรหัสของระบบใช้ไม่ได้", "The system keychain is unavailable")}</h2>
            <p className="mut">
              {t(
                "เปิดอ่านรหัสที่บันทึกไว้ไม่ได้ตอนนี้ ปลดล็อก Keychain, Credential Manager หรือ Secret Service แล้วตรวจอีกครั้ง",
                "Saved entries can't be read right now. Unlock Keychain, Credential Manager or Secret Service, then check again.",
              )}
            </p>
          </div>
          <button className="btn" onClick={() => void retry()}>
            {t("ตรวจอีกครั้ง", "Check again")}
          </button>
        </div>
      )}
      {saved.length === 0 ? (
        <p className="mut">
          {t(
            "ยังไม่มีรหัสหรือคีย์ เลือกเก็บรหัสได้ตอนเข้าสู่ระบบเซิร์ฟเวอร์",
            "Nothing here yet. You can save a password when you sign in to a server.",
          )}
        </p>
      ) : (
        <div className="scrollx">
          <table className="tb">
            <thead>
              <tr>
                <th scope="col" style={{ width: "30%" }}>{t("ใช้กับ", "Used by")}</th>
                <th scope="col" style={{ width: "22%" }}>{t("ชนิด", "Type")}</th>
                <th scope="col" style={{ width: "24%" }}>{t("ไฟล์คีย์", "Key file")}</th>
                <th scope="col">{t("รหัส", "Password")}</th>
              </tr>
            </thead>
            <tbody>
              {saved.map((server) => (
                <tr key={server.id}>
                  <th scope="row" style={{ fontWeight: 600 }}>{server.name}</th>
                  <td>{authName(server.authMethod)}</td>
                  <td className="mono" style={{ fontSize: 12.5 }} title={server.identityPath ?? undefined}>
                    {server.identityPath && baseName(server.identityPath)}
                  </td>
                  <td className="mut">
                    {server.hasCredential
                      ? t("อยู่ในที่เก็บรหัสของระบบ", "In the system keychain")
                      : t("ไม่ได้บันทึก", "Not saved")}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      <div className="col" style={{ gap: 4, paddingTop: 14 }}>
        <h1>{t("เซิร์ฟเวอร์ที่เชื่อถือ", "Trusted servers")}</h1>
        <p className="mut">
          {t(
            "ลายนิ้วมือที่ใช้ตรวจตัวตนของเซิร์ฟเวอร์ทุกครั้งก่อนเข้าสู่ระบบ",
            "Fingerprints checked before every sign-in",
          )}
        </p>
      </div>
      {hostKeys.length === 0 ? (
        <p className="mut">
          {t("จะเพิ่มให้เมื่อคุณยืนยันเซิร์ฟเวอร์ครั้งแรก", "Servers appear here once you confirm them.")}
        </p>
      ) : (
        <div className="scrollx">
          <table className="tb">
            <thead>
              <tr>
                <th scope="col" style={{ width: "22%" }}>{t("เซิร์ฟเวอร์", "Server")}</th>
                <th scope="col" style={{ width: "46%" }}>{t("ลายนิ้วมือ", "Fingerprint")}</th>
                <th scope="col" style={{ width: "14%" }}>{t("สถานะ", "Status")}</th>
                <th scope="col" aria-label={t("คำสั่ง", "Actions")} />
              </tr>
            </thead>
            <tbody>
              {hostKeys.map((key) => {
                const trusted = key.status === "trusted";
                return (
                  <tr key={key.id}>
                    <th scope="row" style={{ fontWeight: 600 }} title={`${key.hostname}:${key.port}`}>{nameOf(key)}</th>
                    <td className="mono" style={{ fontSize: 12.5 }} title={`${key.algorithm} ${key.fingerprint}`}>
                      {key.fingerprint}
                    </td>
                    <td className={trusted ? "ok" : "err"}>
                      {trusted ? t("เชื่อถือ", "Trusted") : t("ยกเลิกแล้ว", "Revoked")}
                    </td>
                    <td>
                      <div className="row" style={{ justifyContent: "flex-end" }}>
                        <button
                          className={trusted ? "btn ghost" : "btn"}
                          style={{ height: 28 }}
                          onClick={() => (trusted ? revoke(key, nameOf(key)) : remove(key))}
                        >
                          {trusted ? t("ยกเลิกคีย์", "Revoke") : t("ลบออกจากรายการ", "Remove")}
                        </button>
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
    </section>
  );
}
