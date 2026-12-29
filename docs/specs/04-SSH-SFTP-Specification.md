# Nex Remote — SSH & SFTP Specification

- **Document ID:** NR-SSH-004
- **Version:** 0.1.0 (short draft)
- **Status:** Draft for review
- **Related:** NR-ARCH-001, NR-DB-002, NR-RUST-003, NR-IPC-006, NR-SEC-007

## 1. ขอบเขต

กำหนดพฤติกรรมของ SSH และ SFTP ใน MVP รวมจุดที่เอกสาร 01 ถึง 03 ยังขาดหรือขัดกัน ไม่รวม tunnel, jump host, monitoring และการเชื่อมต่อใหม่อัตโนมัติ

## 2. ไลบรารี

`russh` 0.67 (backend `ring`) และ `russh-sftp` 4.0 ซ่อนอยู่หลัง port `SshConnector`, `SshTransport` และ `RemoteFiles` เพื่อให้เปลี่ยนได้

## 3. ความพยายามเชื่อมต่อ (connection attempt)

UI สร้าง `attempt_id` ก่อนเรียกคำสั่ง แล้วใช้ id นี้รับสถานะ ตอบคำถาม และยกเลิก

| จาก | ไปได้ |
|---|---|
| `Disconnected` | `Resolving` |
| `Resolving` | `Connecting` |
| `Connecting` | `VerifyingHost` |
| `VerifyingHost` | `Authenticating` |
| `Authenticating` | `Ready` |
| `Ready` | `Closing`, `Closed` |
| `Closing` | `Closed` |
| ทุกสถานะก่อน `Ready` | `Failed`, `Closed` (ยกเลิก) |

`Reconnecting` สงวนไว้หลัง MVP ใน MVP ผู้ใช้กดเชื่อมต่อใหม่เองและได้ shell ใหม่

`connect_timeout` ใช้แยกกับแต่ละช่วง: DNS, TCP, handshake และการตอบกลับของ server แต่ละครั้งตอนล็อกอิน เวลาที่รอผู้ใช้ตอบ prompt ไม่นับ แต่จำกัด 120 วินาที

## 4. Host key

ตรวจทุกครั้งก่อนส่งข้อมูลล็อกอิน โดยเทียบ public key ทั้งก้อน ไม่ใช่เฉพาะ fingerprint

| สถานะ | ผล |
|---|---|
| Trusted | ต่อได้ |
| Unknown | หยุดด้วย `SSH_HOST_KEY_UNKNOWN` ผู้ใช้ยืนยันแล้วลองใหม่ |
| Changed | หยุดด้วย `SSH_HOST_KEY_CHANGED` ไม่มีปุ่มยอมรับในหน้าเชื่อมต่อ ผู้ใช้ต้องยกเลิกคีย์เดิมก่อน แล้วยืนยันคีย์ใหม่เหมือนเซิร์ฟเวอร์ที่ยังไม่รู้จัก |
| Revoked | หยุดด้วย `SSH_HOST_KEY_REVOKED` ต้องลบระเบียนในหน้าตั้งค่าก่อน |

คีย์ที่รอการยืนยันอยู่ใน Rust UI ส่งได้แค่ `pending_id` จึงใส่คีย์ปลอมเข้ามาไม่ได้ client ขออัลกอริทึมที่เคยเชื่อถือก่อน เพื่อไม่ให้ server ที่มีหลายคีย์ถูกมองว่าเปลี่ยนคีย์

hostname เก็บเป็นตัวพิมพ์เล็ก ตัดจุดท้าย และใช้รูปแบบ IPv6 มาตรฐาน

## 5. การล็อกอิน

| วิธี | พฤติกรรม |
|---|---|
| `password` | ใช้ค่าจาก vault หรือถาม ถ้า server ปิด password แต่รับ keyboard-interactive ให้ตอบ prompt เดียวที่ซ่อนข้อความด้วยรหัสเดิม |
| `private_key` | อ่านจากไฟล์ที่ผู้ใช้เลือก `identity_ref` เก็บ path ส่วน vault เก็บเฉพาะ passphrase |
| `agent` | ลองทุกคีย์ใน agent: `SSH_AUTH_SOCK` บน macOS/Linux และ OpenSSH pipe หรือ Pageant บน Windows |
| `keyboard_interactive` | ส่ง prompt ของ server ให้ UI รองรับหลายช่องและหลายรอบ |

ไม่เก็บเนื้อหา private key เพราะ Windows Credential Manager จำกัด 2,560 ไบต์ต่อรายการ รหัสผ่านใหม่จะบันทึกหลังล็อกอินสำเร็จเท่านั้น

## 6. การใช้ transport ร่วมกัน

ใช้ร่วมกันได้เมื่อ server profile, host, port, username, วิธีล็อกอิน, vault reference และ path ของคีย์ตรงกันทั้งหมด และ host key ยังเชื่อถืออยู่ transport ปิดเมื่อ session และ transfer สุดท้ายจบ

OpenSSH ให้ 10 channel ต่อ transport เป็นค่าเริ่มต้น ถ้าเปิดเพิ่มไม่ได้ให้ตอบ `LIMIT_REACHED`

## 7. Terminal

- PTY channel หนึ่งช่องต่อ session ข้อมูลเป็นไบต์ ไม่ถือว่าเป็น UTF-8
- Rust รวมข้อมูลเป็นก้อนไม่เกิน 64 KiB
- UI ยืนยันจำนวนไบต์หลังแสดงผล Rust หยุดอ่านเมื่อค้างเกิน 1 MiB และอ่านต่อเมื่อต่ำกว่า 512 KiB
- input ไม่เกิน 64 KiB ต่อครั้ง และ UI ส่งทีละคำสั่งเพื่อรักษาลำดับ

### Local terminal

อยู่ใน MVP ใช้ `portable-pty` และกติกาบัฟเฟอร์เดียวกับ SSH เปิด shell เริ่มต้นของผู้ใช้ (`$SHELL` บน macOS/Linux และ PowerShell บน Windows) ในโฟลเดอร์ home โดย UI กำหนดโปรแกรมหรืออาร์กิวเมนต์ไม่ได้

### ผลของคำสั่งและโฟลเดอร์

- UI วาดทับ prompt บนจอเท่านั้น ข้อมูลใน terminal และข้อความที่คัดลอกไม่เปลี่ยน
- ผลของคำสั่งมาจาก OSC 133 ที่ shell รายงานเอง ถ้า shell ไม่รายงานจะแสดงเฉพาะเวลา ห้ามเดาผล
- Local terminal: โปรแกรมเพิ่มการรายงานให้ bash, zsh และ PowerShell ตอนเปิด โดยไม่แก้ไฟล์ตั้งค่าของผู้ใช้
- Server: ค่าเริ่มต้นไม่ส่งอะไร ถ้าผู้ใช้เลือก "ทุกเครื่อง" และ shell เป็น bash โปรแกรมจะพิมพ์คำสั่งตั้งค่าหนึ่งบรรทัดที่ prompt แรก แล้วลบออกจากจอและ history ไม่แก้ไฟล์บน server
- git branch อ่านผ่าน exec channel แยก โดยอ่านไฟล์ของ git และไม่เรียก `git` เพราะ config ใน repo สั่งรันโปรแกรมได้

## 8. SFTP และการโอนไฟล์

- path ต้องเป็น absolute ปฏิเสธ `..` และ NUL
- MVP โอนทีละไฟล์ เลือกได้หลายไฟล์ และลบได้เฉพาะโฟลเดอร์ว่าง พักและโอนต่อได้ระหว่างที่โปรแกรมเปิดอยู่ แต่ยังโอนต่อหลังปิดโปรแกรมไม่ได้
- โอนพร้อมกันไม่เกิน 4 รายการ รายงานความคืบหน้าไม่ถี่กว่า 100 ms
- ปลายทางซ้ำ: งานเป็น `paused` พร้อม `needsDecision` แล้วรอ overwrite, keep both หรือ skip
- ไฟล์ใหม่: เขียนลงไฟล์ชั่วคราวในโฟลเดอร์เดียวกันแล้วเปลี่ยนชื่อ ถ้ายกเลิกให้ลบไฟล์ชั่วคราว
- Upload ทับไฟล์เดิม: เขียนลงไฟล์เดิมเพื่อรักษา owner, permission และ symlink ถ้าหยุดกลางทางต้องแจ้งว่าไฟล์ปลายทางไม่สมบูรณ์
- ตรวจขนาดปลายทางก่อนรายงานว่าสำเร็จ
- ชื่อจาก server ถูกแปลงให้ปลอดภัยก่อนสร้างไฟล์ในเครื่อง

## 9. เรื่องที่ยังเปิดอยู่

ทดสอบ agent และ keyboard-interactive บนทุก OS, นโยบายเชื่อมต่อใหม่อัตโนมัติ, การโอนทั้งโฟลเดอร์ และการโอนต่อจากเดิม
