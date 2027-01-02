// Picking the browser that opens websites behind a VPN.
import { useState, type FormEvent } from "react";
import { BROWSERS } from "../lib/destinations";
import { chosenBrowser, pickBrowser } from "../state/destinations";
import { get, useStore, useText, type WebPage } from "../state/store";
import { CloseButton, closeOverlays, Modal } from "./parts";

export function BrowserDialog({ page }: { page: WebPage | null }) {
  const t = useText();
  const browsers = useStore((state) => state.browsers);
  const [picked, setPicked] = useState(() => chosenBrowser(get()) ?? browsers[0] ?? null);
  const title = page ? t(`เปิด ${page.name} ด้วยเบราว์เซอร์ไหน`, `Which browser should open ${page.name}?`) : t("เบราว์เซอร์สำหรับเว็บหลัง VPN", "Browser for websites behind a VPN");
  const submit = (event: FormEvent) => {
    event.preventDefault();
    closeOverlays();
    if (picked) pickBrowser(picked, page);
  };
  return (
    <Modal label={title} width={480}>
      <form className="col" style={{ overflow: "auto", padding: "22px 24px", gap: 16 }} onSubmit={submit}>
        <div className="row" style={{ alignItems: "flex-start" }}>
          <h1 className="grow">{title}</h1>
          <CloseButton />
        </div>
        {browsers.length === 0 && (
          <p className="y">
            {t("ไม่พบเบราว์เซอร์ที่ใช้ได้ ติดตั้ง Edge, Chrome, Firefox, Brave, Vivaldi หรือ Opera ก่อน", "No browser that can do this was found. Install Edge, Chrome, Firefox, Brave, Vivaldi or Opera first.")}
          </p>
        )}
        <div className="brs" role="radiogroup" aria-label={title}>
          {browsers.map((browser) => (
            <label key={browser} className={picked === browser ? "on" : ""}>
              <input type="radio" name="browser" checked={picked === browser} onChange={() => setPicked(browser)} />
              <b>{BROWSERS[browser]}</b>
            </label>
          ))}
        </div>
        <p className="mut">
          {t(
            "โปรแกรมจะเปิดหน้าต่างแยกที่ผ่าน VPN หน้าต่างนี้ไม่ใช้บัญชีหรือบุ๊กมาร์กเดิมของคุณ จึงต้องเข้าระบบครั้งแรกในเบราว์เซอร์แต่ละตัว ส่วนหน้าต่างที่ใช้ประจำจะไม่ผ่าน VPN",
            "It opens a separate window that goes through the VPN. That window does not use your accounts or bookmarks, so you sign in once in each browser you pick. Your usual windows do not go through the VPN.",
          )}
        </p>
        <div className="row vft">
          <span className="grow" />
          <button type="button" className="btn" onClick={closeOverlays}>{t("ยกเลิก", "Cancel")}</button>
          <button className="btn pri" disabled={!picked}>{page ? t("เปิด", "Open") : t("บันทึก", "Save")}</button>
        </div>
      </form>
    </Modal>
  );
}
