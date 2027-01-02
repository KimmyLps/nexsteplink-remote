# Nex Remote — IPC Contract Specification

- **Document ID:** NR-IPC-006
- **Version:** 0.1.0 (short draft)
- **Status:** Draft for review
- **Related:** NR-ARCH-001, NR-RUST-003, NR-SSH-004, NR-SEC-007

## 1. หลักการ

- คำสั่งแคบและมีชนิดชัดเจน ไม่มีคำสั่งที่รับข้อความไปรันเป็นโปรแกรม หรืออ่านไฟล์แบบทั่วไป
- ชนิด TypeScript สร้างจาก Rust ด้วย `ts-rs` จึงไม่เขียนซ้ำสองที่
- Rust ตรวจ input ทุกคำสั่ง และ capability อนุญาตทีละคำสั่ง
- field ใช้ camelCase, id เป็น UUID, เวลาเป็น epoch milliseconds
- หน้าต่างเลือกไฟล์เปิดจาก Rust UI ไม่ส่ง path ในเครื่องสำหรับ upload, download หรือ backup
- หน้าไฟล์แบบสองฝั่งดูได้เฉพาะโฟลเดอร์ที่ผู้ใช้เลือกในหน้าต่างนั้น UI อ้างด้วย id และ Rust ปฏิเสธ `..` กับลิงก์ที่ชี้ออกนอกโฟลเดอร์

## 2. คำสั่ง

| กลุ่ม | คำสั่ง |
|---|---|
| Catalog | `catalog_load`, `server_create`, `server_update`, `server_delete`, `server_place`, `group_create`, `group_update`, `group_delete`, `group_restore`, `tag_create`, `tag_update`, `tag_delete`, `tag_restore`, `tag_assign`, `identity_pick`, `vault_check` |
| Connection | `connection_cancel`, `auth_prompt_respond`, `host_key_trust`, `host_key_list`, `host_key_revoke`, `host_key_delete` |
| Terminal | `terminal_open`, `local_terminal_open`, `terminal_write`, `terminal_ack`, `terminal_resize`, `terminal_folder`, `terminal_close`, `terminal_open_again`, `terminal_end`, `pod_terminal_open` |
| Kept work | `kept_check`, `kept_list`, `kept_servers`, `kept_mark`, `kept_stop` |
| Files | `files_open`, `files_close`, `files_list`, `files_mkdir`, `files_rename`, `files_delete`, `local_folder_pick`, `local_folder_list` |
| Edit | `edit_open`, `edit_save`, `edit_version`, `edit_unsaved`, `nginx_check`, `nginx_reload` |
| Transfer | `transfer_upload`, `transfer_download`, `transfer_resolve`, `transfer_pause`, `transfer_cancel`, `transfer_list`, `transfer_clear` |
| Monitoring | `monitoring_load`, `monitoring_save`, `monitor_open`, `monitor_read`, `monitor_close`, `docker_read`, `docker_stats`, `docker_disk_use`, `docker_logs`, `docker_control` |
| Library | `snippet_list`, `snippet_create`, `snippet_update`, `snippet_delete`, `workspace_load`, `workspace_save`, `settings_load`, `settings_save`, `font_list`, `history_list`, `history_activity`, `history_clear` |
| Import | `import_sources`, `import_read`, `import_pick`, `import_add` |
| On connect | `on_connect_list`, `on_connect_save` |
| Tunnel | `tunnel_list`, `tunnel_save`, `tunnel_delete`, `tunnel_start`, `tunnel_stop`, `tunnel_statuses` |
| VPN | `vpn_list`, `vpn_read`, `vpn_pick`, `vpn_save`, `vpn_delete`, `vpn_restore`, `vpn_password_forget`, `vpn_start`, `vpn_stop`, `vpn_answer`, `vpn_notes`, `vpn_statuses` |
| ปลายทางของโปรแกรมอื่น | `destination_list`, `destination_statuses`, `destination_save`, `destination_delete`, `destination_retry`, `destination_port`, `destination_test`, `destination_open`, `rancher_page_open`, `browser_list`, `browser_windows`, `notice_call` |
| Sync | `sync_list`, `sync_save`, `sync_delete`, `sync_compare`, `sync_run`, `sync_cancel`, `sync_close`, `sync_runs` |
| Rancher | `rancher_list`, `rancher_connect`, `rancher_delete`, `rancher_clusters`, `rancher_load`, `rancher_mark`, `workload_detail`, `workload_log`, `workload_change`, `rollout_list`, `rollout_dismiss` |
| Release | `release_list`, `release_save`, `release_delete`, `release_history`, `release_tags`, `release_images`, `release_connect`, `release_start`, `release_proceed`, `release_answer`, `release_stop`, `release_retry`, `release_close`, `release_runs`, `release_output`, `release_plan_back`, `release_go_back`, `release_export`, `release_import`, `release_logins`, `release_login_forget`, `release_accept`, `release_go_on` |
| Config | `config_compare`, `config_keep` |
| Round | `round_get`, `round_start`, `round_proceed`, `round_halt`, `round_carry_on`, `round_close`, `round_plan_back`, `round_go_back` |
| Log | `logs_sets`, `logs_set_save`, `logs_set_delete`, `logs_show`, `logs_close`, `logs_retry`, `logs_answer`, `logs_query`, `logs_around`, `logs_export` |
| Notification | `notes_load`, `note_add`, `notes_seen`, `notes_clear`, `notice_try`, `chat_save`, `chat_delete`, `chat_try`, `chat_places` |
| Session | `session_list` |
| Backup | `backup_create`, `backup_restore`, `move_holds`, `move_export`, `move_choose`, `move_open`, `move_preview`, `move_import`, `move_undo`, `move_close` |
| App | `app_restart`, `update_check`, `update_open`, `title_button_area` |

## 3. ลำดับการเชื่อมต่อ

`terminal_open`, `files_open`, `tunnel_start` และ `sync_compare` รับ `serverId`, `attemptId`, `secret` (ถ้ามี), `secretFor` (server ที่ถามรหัสนั้น ซึ่งอาจเป็นเครื่องกลาง) และ `remember`

1. UI สร้าง `attemptId` และเรียกคำสั่ง
2. Rust ส่ง `connection.state_changed` ตาม `attemptId` โดย `serverId` คือเครื่องที่กำลังต่อ
3. ถ้าต้องการข้อมูลเพิ่ม คำสั่งจบด้วย `SSH_CREDENTIAL_REQUIRED` หรือ `SSH_HOST_KEY_*` พร้อม `details` UI ถามผู้ใช้แล้วเรียกใหม่
4. prompt จาก server เช่น OTP มาทาง `auth.prompt` และตอบด้วย `auth_prompt_respond` ระหว่างที่คำสั่งเดิมยังรออยู่
5. `connection_cancel` เรียกซ้ำได้โดยไม่เกิดข้อผิดพลาด

## 4. Event

ทุก event ส่งบนช่อง `app-event` ช่องเดียว ในรูป `{ eventId, eventType, occurredAt, payload }`

| `eventType` | ใช้เมื่อ |
|---|---|
| `connection.state_changed` | สถานะของ attempt เปลี่ยน |
| `auth.prompt` | server ถามข้อมูลล็อกอินเพิ่ม |
| `session.created`, `session.closed` | session เริ่มหรือจบ |
| `transfer.updated` | สถานะหรือความคืบหน้าของการโอนเปลี่ยน |
| `tunnel.updated` | สถานะหรือจำนวนการเชื่อมต่อของ tunnel เปลี่ยน |
| `vpn.updated` | สถานะหรือคำถามของ VPN เปลี่ยน |
| `destination.updated` | พอร์ตหรือการใช้งานของปลายทางเปลี่ยน |
| `browser.updated` | หน้าต่างเบราว์เซอร์ที่ผ่าน VPN เปิดหรือปิด |
| `sync.updated` | สถานะหรือความคืบหน้าของการซิงก์เปลี่ยน |
| `release.updated` | สถานะหรือขั้นของ release เปลี่ยน (ผลลัพธ์ของคำสั่งอ่านด้วย `release_output`) |
| `rollout.updated` | ความคืบหน้าของการเปลี่ยน image ใน Rancher เปลี่ยน |
| `round.updated` | รอบที่ออกหลาย app เปลี่ยน |
| `logs.updated` | มีบรรทัดใหม่หรือสถานะของแหล่ง log เปลี่ยน (อ่านบรรทัดด้วย `logs_query`) |
| `note.unsent` | ส่งการแจ้งเตือนเข้าแชตไม่ได้ |
| `note.opened` | ผู้ใช้กดการแจ้งเตือนของระบบ |
| `events.missed` | UI รับไม่ทัน ต้องเรียก `session_list`, `transfer_list`, `tunnel_statuses`, `vpn_statuses`, `sync_runs`, `release_runs` และ `rollout_list` ใหม่ |

คิวจำกัด 1,024 event เนื้อหาใน terminal ไม่ผ่าน event แต่ใช้ Tauri `Channel` แบบไบต์ของแต่ละ session

## 5. ข้อผิดพลาด

`{ code, message, retryable, details, jumpServerId }` โดย `code` คงที่ ส่วน `message` แสดงให้ผู้ใช้ได้ ข้อความดิบจากไลบรารีอยู่เฉพาะใน log

| กลุ่ม | รหัส |
|---|---|
| ทั่วไป | `VALIDATION_FAILED`, `NOT_FOUND`, `CONFLICT`, `LIMIT_REACHED`, `CANCELLED`, `SHUTTING_DOWN`, `INTERNAL` |
| SSH | `SSH_DNS_FAILED`, `SSH_TIMEOUT`, `SSH_UNREACHABLE`, `SSH_HOST_KEY_UNKNOWN`, `SSH_HOST_KEY_CHANGED`, `SSH_HOST_KEY_REVOKED`, `SSH_CREDENTIAL_REQUIRED`, `SSH_AUTH_FAILED`, `SSH_KEY_UNREADABLE`, `SSH_AGENT_UNAVAILABLE`, `SSH_PROTOCOL`, `SSH_CONNECTION_LOST`, `SSH_JUMP_REFUSED` |
| ไฟล์ | `SFTP_PERMISSION_DENIED`, `SFTP_NOT_FOUND`, `SFTP_UNAVAILABLE`, `SFTP_FAILED`, `TRANSFER_INTERRUPTED`, `TRANSFER_INCOMPLETE`, `LOCAL_FILE_FAILED` |
| Tunnel | `TUNNEL_PORT_IN_USE` (`details` มีพอร์ตว่างถัดไป), `TUNNEL_REFUSED`, `TUNNEL_FORBIDDEN` |
| Sync และนำเข้า | `SYNC_CHANGED`, `IMPORT_UNREADABLE` |
| Monitoring | `MONITORING_UNSUPPORTED`, `DOCKER_FAILED` |
| ข้อมูล | `DB_BUSY`, `DB_FAILED`, `BACKUP_INVALID`, `VAULT_ACCESS_DENIED`, `VAULT_UNAVAILABLE` |

## 6. การเปลี่ยนสัญญา

UI และ Rust ออกพร้อมกันในโปรแกรมเดียว จึงไม่รองรับหลายเวอร์ชันพร้อมกัน CI ต้องล้มเหลวถ้าไฟล์ชนิด TypeScript ไม่ตรงกับ Rust
