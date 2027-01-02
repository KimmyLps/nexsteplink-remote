# Nex Remote — Database Schema & ERD Specification

- **Document ID:** NR-DB-002
- **Version:** 1.0.0
- **Status:** Engineering Draft
- **Database:** SQLite 3
- **Access Layer:** Rust + SQLx
- **Migration:** SQLx Migrations
- **Platforms:** Windows, macOS, Linux

## 1. Purpose and Scope

กำหนดโครงสร้างฐานข้อมูล Local-first สำหรับ Nex Remote ครอบคลุม Server Manager, SSH host trust, Workspace, Settings, Connection History, SFTP Transfer Metadata และ Quick Tools

หลักการสำคัญ:
- SQLite เก็บข้อมูลการตั้งค่าและ Metadata
- Password, Private Key Content, Passphrase และ Token ต้องเก็บใน OS Credential Vault เท่านั้น
- Active SSH sessions, terminal buffers และ in-memory state ไม่ใช่ข้อมูลถาวร
- UUID v4 ใช้เป็น Primary Key ในรูปแบบ TEXT
- Timestamp ใช้ Unix Epoch Milliseconds (UTC)
- Boolean ใช้ INTEGER 0/1

## 2. Storage Boundaries

| Storage | Data |
|---|---|
| SQLite | Server profiles, groups, tags, workspace, settings, history, transfer metadata |
| OS Credential Vault | Passwords, passphrases, secret material |
| Local file system | User-selected key file references, exports and backups |
| Process memory | Active sessions, transient tokens, terminal buffers |

`credential_ref` และ `identity_ref` เป็น opaque references เท่านั้น ไม่ใช่ secret values.

## 3. Logical ERD

```mermaid
erDiagram
  SERVER_GROUPS ||--o{ SERVER_GROUPS : parent
  SERVER_GROUPS ||--o{ SERVERS : contains
  SERVERS ||--o{ SERVER_TAG_ASSIGNMENTS : has
  SERVER_TAGS ||--o{ SERVER_TAG_ASSIGNMENTS : assigned
  SERVERS ||--o{ HOST_TRUST_RECORDS : trust
  WORKSPACES ||--o{ WORKSPACE_TABS : contains
  SERVERS ||--o{ WORKSPACE_TABS : referenced
  SERVERS ||--o{ CONNECTION_HISTORY : history
  SERVERS ||--o{ TRANSFER_JOBS : transfers
  SERVERS ||--o| MONITORING_PREFERENCES : monitoring

  SERVER_GROUPS {
    text id PK
    text name
    text parent_id FK
    integer sort_order
    integer created_at
    integer updated_at
  }
  SERVERS {
    text id PK
    text group_id FK
    text name
    text hostname
    integer port
    text username
    text auth_method
    text credential_ref
    text identity_ref
    integer created_at
    integer updated_at
  }
  SERVER_TAGS {
    text id PK
    text name
    text color
  }
  SERVER_TAG_ASSIGNMENTS {
    text server_id PK,FK
    text tag_id PK,FK
  }
  HOST_TRUST_RECORDS {
    text id PK
    text server_id FK
    text hostname
    integer port
    text algorithm
    text fingerprint
    blob public_key
    text trust_status
  }
  WORKSPACES {
    text id PK
    text name
    integer is_default
  }
  WORKSPACE_TABS {
    text id PK
    text workspace_id FK
    text server_id FK
    text tab_type
    text title
    integer sort_order
    text config_json
  }
  CONNECTION_HISTORY {
    text id PK
    text server_id FK
    text status
    integer started_at
    integer ended_at
    integer latency_ms
    text error_code
  }
  TRANSFER_JOBS {
    text id PK
    text server_id FK
    text direction
    text status
    text local_path
    text remote_path
    integer file_size
    integer transferred_bytes
  }
  MONITORING_PREFERENCES {
    text id PK
    text server_id FK
    integer enabled
    integer interval_seconds
    text metrics_json
  }
```

## 4. Naming and Data Type Conventions

| Item | Convention |
|---|---|
| Table | plural `snake_case` |
| Column | `snake_case` |
| Primary key | `id TEXT` |
| Foreign key | `{entity}_id TEXT` |
| Index | `idx_{table}_{columns}` |
| Unique index | `uq_{table}_{columns}` |
| Boolean | INTEGER with CHECK 0/1 |
| Timestamp | INTEGER epoch milliseconds |
| JSON | TEXT validated with `json_valid()` |
| Binary public key | BLOB |

## 5. SQLite Initialization

```sql
PRAGMA foreign_keys = ON;
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA busy_timeout = 5000;
PRAGMA temp_store = MEMORY;
```

Recommended initial cache setting: `PRAGMA cache_size = -8000;` (approximately 8 MiB). Validate actual behavior on target platforms. Apply connection-scoped pragmas to every pooled connection where applicable. WAL is not suitable for every network filesystem; keep the database in the app's local data directory.

## 6. SQL DDL

The following is the consolidated initial schema. In production, split it into immutable, ordered migration files.

### 6.1 Server Groups

```sql
CREATE TABLE server_groups (
  id TEXT PRIMARY KEY NOT NULL,
  name TEXT NOT NULL,
  parent_id TEXT,
  sort_order INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  FOREIGN KEY (parent_id) REFERENCES server_groups(id) ON DELETE RESTRICT,
  CHECK (length(trim(name)) > 0),
  CHECK (parent_id IS NULL OR parent_id <> id)
);
CREATE INDEX idx_server_groups_parent ON server_groups(parent_id, sort_order);
```

Application logic must prevent multi-level cycles when moving groups; the simple self-reference CHECK only prevents a group from being its own immediate parent.

Two groups under the same parent can't share a name, ignoring case; the application checks this. Deleting a group never deletes a server: in one transaction its servers and subgroups move to its parent, or to the top level, and then the empty group is deleted.

### 6.2 Servers

```sql
CREATE TABLE servers (
  id TEXT PRIMARY KEY NOT NULL,
  group_id TEXT,
  name TEXT NOT NULL,
  hostname TEXT NOT NULL,
  port INTEGER NOT NULL DEFAULT 22,
  username TEXT NOT NULL,
  auth_method TEXT NOT NULL DEFAULT 'password',
  credential_ref TEXT,
  identity_ref TEXT,
  connect_timeout INTEGER NOT NULL DEFAULT 15,
  keepalive_interval INTEGER NOT NULL DEFAULT 30,
  terminal_type TEXT NOT NULL DEFAULT 'xterm-256color',
  notes TEXT,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  FOREIGN KEY (group_id) REFERENCES server_groups(id) ON DELETE SET NULL,
  CHECK (length(trim(name)) > 0),
  CHECK (length(trim(hostname)) > 0),
  CHECK (port BETWEEN 1 AND 65535),
  CHECK (length(trim(username)) > 0),
  CHECK (auth_method IN ('password','private_key','agent','keyboard_interactive')),
  CHECK (connect_timeout BETWEEN 1 AND 300),
  CHECK (keepalive_interval BETWEEN 0 AND 600)
);
CREATE INDEX idx_servers_group ON servers(group_id);
CREATE INDEX idx_servers_hostname ON servers(hostname);
CREATE INDEX idx_servers_updated ON servers(updated_at DESC);
```

`credential_ref` identifies a secret in the OS vault. `identity_ref` identifies a configured SSH identity or agent reference. Never store key bytes or password values here.

### 6.3 Tags

```sql
CREATE TABLE server_tags (
  id TEXT PRIMARY KEY NOT NULL,
  name TEXT NOT NULL COLLATE NOCASE,
  color TEXT,
  created_at INTEGER NOT NULL,
  CHECK (length(trim(name)) > 0)
);
CREATE UNIQUE INDEX uq_server_tags_name ON server_tags(name);

CREATE TABLE server_tag_assignments (
  server_id TEXT NOT NULL,
  tag_id TEXT NOT NULL,
  PRIMARY KEY (server_id, tag_id),
  FOREIGN KEY (server_id) REFERENCES servers(id) ON DELETE CASCADE,
  FOREIGN KEY (tag_id) REFERENCES server_tags(id) ON DELETE CASCADE
);
CREATE INDEX idx_server_tag_assignments_tag ON server_tag_assignments(tag_id);
```

### 6.4 Host Trust Records

```sql
CREATE TABLE host_trust_records (
  id TEXT PRIMARY KEY NOT NULL,
  server_id TEXT,
  hostname TEXT NOT NULL,
  port INTEGER NOT NULL,
  algorithm TEXT NOT NULL,
  fingerprint TEXT NOT NULL,
  public_key BLOB NOT NULL,
  trust_status TEXT NOT NULL DEFAULT 'pending',
  first_seen_at INTEGER NOT NULL,
  last_verified_at INTEGER,
  FOREIGN KEY (server_id) REFERENCES servers(id) ON DELETE SET NULL,
  CHECK (port BETWEEN 1 AND 65535),
  CHECK (trust_status IN ('pending','trusted','revoked'))
);
CREATE UNIQUE INDEX uq_host_trust_identity
  ON host_trust_records(hostname, port, algorithm, fingerprint);
CREATE INDEX idx_host_trust_hostname
  ON host_trust_records(hostname, port);
```

The public host key is not secret. The client must verify that the presented key matches a trusted record. A changed key must produce a blocking warning; never auto-trust a replacement. Consider host canonicalization (DNS case, IPv6 formatting and port) consistently before lookup.

### 6.5 Workspaces and Tabs

```sql
CREATE TABLE workspaces (
  id TEXT PRIMARY KEY NOT NULL,
  name TEXT NOT NULL,
  is_default INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  CHECK (length(trim(name)) > 0),
  CHECK (is_default IN (0,1))
);
CREATE UNIQUE INDEX uq_workspaces_default
  ON workspaces(is_default) WHERE is_default = 1;

CREATE TABLE workspace_tabs (
  id TEXT PRIMARY KEY NOT NULL,
  workspace_id TEXT NOT NULL,
  server_id TEXT,
  tab_type TEXT NOT NULL,
  title TEXT NOT NULL,
  sort_order INTEGER NOT NULL DEFAULT 0,
  config_json TEXT NOT NULL DEFAULT '{}',
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  FOREIGN KEY (workspace_id) REFERENCES workspaces(id) ON DELETE CASCADE,
  FOREIGN KEY (server_id) REFERENCES servers(id) ON DELETE SET NULL,
  CHECK (tab_type IN ('terminal','sftp','monitoring','local_terminal')),
  CHECK (json_valid(config_json))
);
CREATE INDEX idx_workspace_tabs_workspace
  ON workspace_tabs(workspace_id, sort_order);
```

Workspace restoration recreates disconnected tab placeholders, not live sessions. Validate JSON shape and version in Rust; `json_valid()` only validates syntax.

### 6.6 Settings

```sql
CREATE TABLE app_settings (
  key TEXT PRIMARY KEY NOT NULL,
  value_json TEXT NOT NULL,
  updated_at INTEGER NOT NULL,
  CHECK (json_valid(value_json))
);
```

Use namespaced keys such as `appearance`, `terminal`, `connection` and `security`. Do not store secrets or vault contents.

### 6.7 Connection History

```sql
CREATE TABLE connection_history (
  id TEXT PRIMARY KEY NOT NULL,
  server_id TEXT,
  status TEXT NOT NULL,
  started_at INTEGER NOT NULL,
  ended_at INTEGER,
  latency_ms INTEGER,
  error_code TEXT,
  FOREIGN KEY (server_id) REFERENCES servers(id) ON DELETE SET NULL,
  CHECK (status IN ('connected','failed','disconnected','cancelled')),
  CHECK (latency_ms IS NULL OR latency_ms >= 0),
  CHECK (ended_at IS NULL OR ended_at >= started_at)
);
CREATE INDEX idx_connection_history_server
  ON connection_history(server_id, started_at DESC);
CREATE INDEX idx_connection_history_started
  ON connection_history(started_at DESC);
```

Store metadata only. Do not record terminal content, commands, authentication payloads or secrets.

### 6.8 Transfer Jobs

```sql
CREATE TABLE transfer_jobs (
  id TEXT PRIMARY KEY NOT NULL,
  server_id TEXT,
  direction TEXT NOT NULL,
  status TEXT NOT NULL,
  local_path TEXT NOT NULL,
  remote_path TEXT NOT NULL,
  file_size INTEGER,
  transferred_bytes INTEGER NOT NULL DEFAULT 0,
  error_code TEXT,
  created_at INTEGER NOT NULL,
  started_at INTEGER,
  completed_at INTEGER,
  FOREIGN KEY (server_id) REFERENCES servers(id) ON DELETE SET NULL,
  CHECK (direction IN ('upload','download')),
  CHECK (status IN ('queued','running','paused','completed','failed','cancelled')),
  CHECK (file_size IS NULL OR file_size >= 0),
  CHECK (transferred_bytes >= 0),
  CHECK (file_size IS NULL OR transferred_bytes <= file_size)
);
CREATE INDEX idx_transfer_jobs_status ON transfer_jobs(status, created_at DESC);
CREATE INDEX idx_transfer_jobs_server ON transfer_jobs(server_id, created_at DESC);
```

Paths may reveal usernames or directory structure. Keep them local, do not include them in telemetry, and provide history-clearing controls. A completed transfer record does not imply that the transferred file is retained by the app.

### 6.9 Command Snippets

```sql
CREATE TABLE command_snippets (
  id TEXT PRIMARY KEY NOT NULL,
  name TEXT NOT NULL,
  description TEXT,
  command_text TEXT NOT NULL,
  category TEXT,
  is_favorite INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  CHECK (length(trim(name)) > 0),
  CHECK (length(trim(command_text)) > 0),
  CHECK (is_favorite IN (0,1))
);
CREATE INDEX idx_command_snippets_category ON command_snippets(category);
CREATE INDEX idx_command_snippets_favorite ON command_snippets(is_favorite);
```

Selecting a snippet must not execute it automatically. Require explicit user action to send a command to a terminal.

### 6.10 Monitoring Preferences (v1.x)

```sql
CREATE TABLE monitoring_preferences (
  id TEXT PRIMARY KEY NOT NULL,
  server_id TEXT NOT NULL UNIQUE,
  enabled INTEGER NOT NULL DEFAULT 0,
  interval_seconds INTEGER NOT NULL DEFAULT 30,
  metrics_json TEXT NOT NULL DEFAULT '{}',
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  FOREIGN KEY (server_id) REFERENCES servers(id) ON DELETE CASCADE,
  CHECK (enabled IN (0,1)),
  CHECK (interval_seconds BETWEEN 5 AND 3600),
  CHECK (json_valid(metrics_json))
);
```

### 6.11 Commands on Connecting, Tunnels and Folder Pairs (v1.x)

```sql
CREATE TABLE server_on_connect (
  server_id TEXT PRIMARY KEY NOT NULL,
  commands_json TEXT NOT NULL,
  after_reconnect INTEGER NOT NULL DEFAULT 0,
  in_splits INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  FOREIGN KEY (server_id) REFERENCES servers(id) ON DELETE CASCADE,
  CHECK (json_valid(commands_json)),
  CHECK (after_reconnect IN (0,1)),
  CHECK (in_splits IN (0,1))
);

CREATE TABLE tunnels (
  id TEXT PRIMARY KEY NOT NULL,
  server_id TEXT NOT NULL,
  name TEXT NOT NULL,
  kind TEXT NOT NULL,
  listen_port INTEGER NOT NULL,
  target_host TEXT,
  target_port INTEGER,
  start_with_app INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  FOREIGN KEY (server_id) REFERENCES servers(id) ON DELETE CASCADE,
  CHECK (kind IN ('local','remote','socks')),
  CHECK (listen_port BETWEEN 1 AND 65535),
  CHECK (target_port IS NULL OR target_port BETWEEN 1 AND 65535),
  CHECK ((kind = 'socks') = (target_host IS NULL)),
  CHECK ((target_host IS NULL) = (target_port IS NULL)),
  CHECK (start_with_app IN (0,1))
);
CREATE INDEX idx_tunnels_server ON tunnels(server_id);

CREATE TABLE sync_pairs (
  id TEXT PRIMARY KEY NOT NULL,
  server_id TEXT NOT NULL,
  name TEXT NOT NULL,
  local_path TEXT NOT NULL,
  remote_path TEXT NOT NULL,
  direction TEXT NOT NULL,
  excludes_json TEXT NOT NULL,
  last_synced_at INTEGER,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  FOREIGN KEY (server_id) REFERENCES servers(id) ON DELETE CASCADE,
  CHECK (direction IN ('upload','download')),
  CHECK (json_valid(excludes_json))
);
CREATE INDEX idx_sync_pairs_server ON sync_pairs(server_id);
```

No passwords, and no state of what is running: a tunnel or a sync that was on when the app closed is off when it opens, unless the tunnel has `start_with_app`.

### 6.12 Jump Servers (v1.x)

```sql
ALTER TABLE servers ADD COLUMN jump_server_id TEXT
  REFERENCES servers(id) DEFERRABLE INITIALLY DEFERRED;
CREATE INDEX idx_servers_jump ON servers(jump_server_id);
```

The saved server that this one is reached through, or `NULL` for a direct connection. The use case refuses circles and more than 8 jumps, and refuses to delete a server that others go through.

### 6.13 Rancher and Releases (v1.x)

```sql
CREATE TABLE ranchers (
  id TEXT PRIMARY KEY NOT NULL,
  address TEXT NOT NULL UNIQUE,
  token_ref TEXT,
  token_expires_at TEXT,
  trusted_fingerprint TEXT,
  trusted_issuer BLOB,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);

-- A namespace that isn't here counts as Production.
CREATE TABLE namespace_environments (
  rancher_id TEXT NOT NULL,
  cluster TEXT NOT NULL,
  namespace TEXT NOT NULL,
  environment TEXT NOT NULL,
  PRIMARY KEY (rancher_id, cluster, namespace),
  FOREIGN KEY (rancher_id) REFERENCES ranchers(id) ON DELETE CASCADE,
  CHECK (environment IN ('production','staging','development'))
);

CREATE TABLE release_apps (
  id TEXT PRIMARY KEY NOT NULL,
  name TEXT NOT NULL,
  server_id TEXT,
  share_id TEXT UNIQUE,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  -- Another account that does the work: {"with","user"}.
  run_as_json TEXT CHECK (run_as_json IS NULL OR json_valid(run_as_json)),
  FOREIGN KEY (server_id) REFERENCES servers(id) ON DELETE SET NULL
);
CREATE INDEX idx_release_apps_server ON release_apps(server_id);

-- One environment of an app, with a build of its own.
CREATE TABLE release_tracks (
  id TEXT PRIMARY KEY NOT NULL,
  app_id TEXT NOT NULL,
  position INTEGER NOT NULL,
  name TEXT NOT NULL,
  folder TEXT NOT NULL,
  branch TEXT NOT NULL,
  image TEXT NOT NULL,
  tag_rule TEXT NOT NULL,
  compare_json TEXT NOT NULL,
  steps_json TEXT NOT NULL,
  FOREIGN KEY (app_id) REFERENCES release_apps(id) ON DELETE CASCADE,
  CHECK (json_valid(compare_json)),
  CHECK (json_valid(steps_json))
);
CREATE INDEX idx_release_tracks_app ON release_tracks(app_id, position);

CREATE TABLE releases (
  id TEXT PRIMARY KEY NOT NULL,
  track_id TEXT NOT NULL,
  tag TEXT NOT NULL,
  commit_id TEXT,
  outcome TEXT NOT NULL,
  changes_json TEXT NOT NULL,
  released_at INTEGER NOT NULL,
  FOREIGN KEY (track_id) REFERENCES release_tracks(id) ON DELETE CASCADE,
  CHECK (outcome IN ('partial','released','rolledBack')),
  CHECK (json_valid(changes_json))
);
CREATE INDEX idx_releases_track ON releases(track_id, released_at);

-- Answers to sign-in questions that the user chose to keep.
CREATE TABLE release_logins (
  id TEXT PRIMARY KEY NOT NULL,
  server_id TEXT NOT NULL,
  asker TEXT NOT NULL,
  question TEXT NOT NULL,
  secret_ref TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  UNIQUE (server_id, asker, question),
  FOREIGN KEY (server_id) REFERENCES servers(id) ON DELETE CASCADE
);
```

- The Rancher token is in the operating system's vault. `ranchers.token_ref` is only its reference.
- A namespace without a row in `namespace_environments` counts as Production, so a new namespace always asks before a change.
- An app has any number of environments (`release_tracks`), in the team's own order and with names of their own. The name and the order never decide whether the app asks.
- `release_logins` lists only answers the user ticked to keep. The answer is in the vault and `secret_ref` is its reference. A user name inside a URL is taken out of `question`.
- A run in progress is not saved. `releases` holds only what changed in Rancher.

### 6.14 Notifications, Log Sets and Review (v1.x)
```sql
-- What the user was told about, newest hundred only.
CREATE TABLE notes (
  id TEXT PRIMARY KEY NOT NULL,
  kind TEXT NOT NULL,
  title TEXT NOT NULL,
  detail TEXT NOT NULL,
  target_json TEXT NOT NULL CHECK (json_valid(target_json)),
  unsent_json TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(unsent_json)),
  is_seen INTEGER NOT NULL DEFAULT 0 CHECK (is_seen IN (0, 1)),
  created_at INTEGER NOT NULL
);

-- Team chats that hear about it too.
-- The token or link is in the operating system's vault; only its reference is here.
CREATE TABLE chats (
  id TEXT PRIMARY KEY NOT NULL,
  service TEXT NOT NULL CHECK (service IN ('line', 'teams', 'slack', 'discord', 'telegram')),
  name TEXT NOT NULL,
  place TEXT,
  place_name TEXT,
  is_production_only INTEGER NOT NULL DEFAULT 0 CHECK (is_production_only IN (0, 1)),
  kinds_json TEXT NOT NULL CHECK (json_valid(kinds_json)),
  secret_ref TEXT NOT NULL,
  created_at INTEGER NOT NULL
);

-- Logs that the user reads together. The lines themselves are never stored.
CREATE TABLE log_sets (
  id TEXT PRIMARY KEY NOT NULL,
  name TEXT NOT NULL,
  places_json TEXT NOT NULL CHECK (json_valid(places_json)),
  created_at INTEGER NOT NULL
);

-- Set for a setup that came from a backup file, until the user has read its commands here.
ALTER TABLE release_apps ADD COLUMN needs_review INTEGER NOT NULL DEFAULT 0 CHECK (needs_review IN (0, 1));
```

- `notes` keeps the newest 100. `unsent_json` names the chats that a note did not reach.
- The lines of a log are never stored. A set only says where to read.

### 6.15 Accepted Config Differences and Kept Work (v1.x)
```sql
-- Differences between two environments that the user has looked at and accepted.
-- The mark changes when a value does. It holds no value, and nothing of a secret.
CREATE TABLE kept_config (
  app_id TEXT NOT NULL,
  place TEXT NOT NULL,
  row_name TEXT NOT NULL,
  mark TEXT NOT NULL,
  PRIMARY KEY (app_id, place, row_name),
  FOREIGN KEY (app_id) REFERENCES release_apps(id) ON DELETE CASCADE
);

-- Servers whose terminals go on through a dropped connection.
ALTER TABLE servers ADD COLUMN keeps_work INTEGER NOT NULL DEFAULT 0 CHECK (keeps_work IN (0, 1));

-- Servers where work was left running, to look at when the app starts. What ran there isn't kept.
CREATE TABLE left_work (
  server_id TEXT NOT NULL PRIMARY KEY,
  FOREIGN KEY (server_id) REFERENCES servers(id) ON DELETE CASCADE
);
```

- The command of work that was left is only a label in the tmux on that server.

### 6.16 VPNs (v1.x)
```sql
-- VPNs that exist inside the app only.
CREATE TABLE vpns (
  id TEXT PRIMARY KEY NOT NULL,
  name TEXT NOT NULL,
  settings_json TEXT NOT NULL,
  summary_json TEXT NOT NULL,
  key_ref TEXT,
  password_ref TEXT,
  trusted_fingerprint TEXT,
  trusted_issuer BLOB,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);

-- Without a foreign key on purpose: once its VPN is gone, a server must refuse to connect rather
-- than be tried directly, where the same address may be another machine.
ALTER TABLE servers ADD COLUMN vpn_id TEXT;
ALTER TABLE ranchers ADD COLUMN vpn_id TEXT;
CREATE INDEX idx_servers_vpn ON servers(vpn_id);

-- The same private address behind two VPNs is two machines. Empty means reached without one.
ALTER TABLE host_trust_records ADD COLUMN vpn_id TEXT NOT NULL DEFAULT '';
DROP INDEX uq_host_trust_identity;
CREATE UNIQUE INDEX uq_host_trust_identity
  ON host_trust_records(hostname, port, vpn_id, algorithm, fingerprint);
```

### 6.17 Destinations for other programs (v1.x)

```sql
-- Places that programs outside the app reach through one of its VPNs. Not in NR-DB-002.
-- `vpn_id` has no foreign key on purpose: once its VPN is gone, a destination must refuse to
-- connect rather than lead to the same address without it.
CREATE TABLE destinations (
  id TEXT PRIMARY KEY NOT NULL,
  name TEXT NOT NULL,
  kind TEXT NOT NULL,
  host TEXT NOT NULL,
  port INTEGER NOT NULL,
  url TEXT,
  vpn_id TEXT NOT NULL,
  local_port INTEGER,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);

-- A browser that is still open keeps using the port it was started with.
CREATE TABLE vpn_browser_ports (
  vpn_id TEXT PRIMARY KEY NOT NULL,
  port INTEGER NOT NULL
);
```

- `settings_json` and `summary_json` hold no secret. The imported file, shared key and password are in the OS vault, and the columns hold references.
- A server behind a jump server has no `vpn_id` of its own. The first machine on the way decides.

## 7. Table Inventory and Module Ownership

| Table | Owning module | Release |
|---|---|---|
| `server_groups` | Server Manager | MVP |
| `servers` | Server Manager | MVP |
| `server_tags` | Server Manager | MVP |
| `server_tag_assignments` | Server Manager | MVP |
| `host_trust_records` | SSH Security | MVP |
| `workspaces` | Workspace | MVP |
| `workspace_tabs` | Workspace | MVP |
| `app_settings` | Settings | MVP |
| `connection_history` | Connection Manager | MVP |
| `transfer_jobs` | SFTP | MVP |
| `command_snippets` | Quick Tools | MVP |
| `monitoring_preferences` | Monitoring | v1.x |
| `server_on_connect` | Server Manager | v1.x |
| `tunnels` | Tunnels | v1.x |
| `sync_pairs` | Folder Sync | v1.x |
| `ranchers` | Rancher | v1.x |
| `namespace_environments` | Rancher | v1.x |
| `release_apps` | Release | v1.x |
| `release_tracks` | Release | v1.x |
| `releases` | Release | v1.x |
| `release_logins` | Release | v1.x |
| `notes` | Notifications | v1.x |
| `chats` | Notifications | v1.x |
| `log_sets` | Logs | v1.x |
| `kept_config` | Release | v1.x |
| `left_work` | Terminal | v1.x |
| `vpns` | VPN | v1.x |
| `destinations` | VPN | v1.x |
| `vpn_browser_ports` | VPN | v1.x |

## 8. Repository Layer

Suggested structure:

```text
src-tauri/src/infrastructure/database/
  mod.rs
  pool.rs
  migration.rs
  transaction.rs
  repositories/
    server_repository.rs
    group_repository.rs
    tag_repository.rs
    host_trust_repository.rs
    workspace_repository.rs
    settings_repository.rs
    history_repository.rs
    transfer_repository.rs
    snippet_repository.rs
```

Example contract:

```rust
#[async_trait::async_trait]
pub trait ServerRepository: Send + Sync {
    async fn create(&self, input: CreateServerInput) -> Result<ServerProfile, AppError>;
    async fn get_by_id(&self, id: &str) -> Result<Option<ServerProfile>, AppError>;
    async fn list(&self, filter: ServerFilter) -> Result<Vec<ServerProfile>, AppError>;
    async fn update(&self, id: &str, input: UpdateServerInput) -> Result<ServerProfile, AppError>;
    async fn delete(&self, id: &str) -> Result<(), AppError>;
}
```

DTO returned to the frontend should expose only safe profile metadata. Avoid exposing vault references unless a specific use case requires them.

## 9. Transaction and Vault Coordination

SQLite transactions protect related database changes, such as inserting a server and its tag assignments. OS Vault operations are outside SQLite transactions and cannot be made atomically with them.

Recommended credential-save workflow:
1. Generate a new opaque credential reference.
2. Store the secret in OS Vault.
3. Persist the reference in SQLite.
4. If the database write fails, attempt to delete the newly created vault entry.
5. If cleanup fails, log a redacted recovery warning and provide a safe cleanup path.

For credential replacement, use a staged reference or preserve the old reference until the new vault entry and database update succeed. Never fall back to plaintext if the vault is unavailable.

Example database transaction:

```rust
pub async fn insert_server_with_tags(
    pool: &sqlx::SqlitePool,
    server: &ServerInsert,
    tag_ids: &[String],
) -> Result<(), AppError> {
    let mut tx = pool.begin().await?;

    sqlx::query(
        "INSERT INTO servers
         (id, name, hostname, port, username, auth_method, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)"
    )
    .bind(&server.id)
    .bind(&server.name)
    .bind(&server.hostname)
    .bind(server.port)
    .bind(&server.username)
    .bind(&server.auth_method)
    .bind(server.created_at)
    .bind(server.updated_at)
    .execute(&mut *tx)
    .await?;

    for tag_id in tag_ids {
        sqlx::query(
            "INSERT INTO server_tag_assignments (server_id, tag_id) VALUES (?, ?)"
        )
        .bind(&server.id)
        .bind(tag_id)
        .execute(&mut *tx)
        .await?;
    }

    tx.commit().await?;
    Ok(())
}
```

## 10. Migration Strategy

Use ordered, immutable SQLx migrations:

```text
src-tauri/migrations/
  0001_initial_schema.sql
  0002_add_server_tags.sql
  0003_add_host_trust_records.sql
  0004_add_workspace.sql
  0005_add_connection_history.sql
  0006_add_sftp_transfer_jobs.sql
  0007_add_command_snippets.sql
  0008_add_monitoring_preferences.sql
```

Example:

```rust
pub async fn run_migrations(
    pool: &sqlx::SqlitePool,
) -> Result<(), sqlx::migrate::MigrateError> {
    sqlx::migrate!("./migrations").run(pool).await
}
```

Rules:
- Never edit a migration already shipped to users.
- Add a new migration for every schema change.
- Test fresh install and upgrade from every supported prior version.
- Back up before destructive or data-rewriting migrations.
- Keep migrations short and deterministic.
- Validate schema version and database integrity at startup.
- Include migration failure recovery instructions in release notes.

## 11. Backup, Restore and Retention

### Backup
- Prefer SQLite Online Backup API.
- Alternatively, stop database writes, checkpoint WAL, close connections, then copy the database and any required files using a controlled procedure.
- Do not copy only the `.db` file while an active WAL database is being modified.
- Validate backups by opening a copy and running integrity checks.
- Encrypt exported backups if they contain sensitive server metadata.
- Explain that vault secrets are stored separately and may not be included in a database backup.

### Moving to another computer
- One file in a format of its own, encrypted with a key derived from the user's passphrase (Argon2id, then ChaCha20-Poly1305).
- Holds servers, groups, tags, releases, Rancher addresses, snippets, tunnels, folder syncs, log sets, notifications, host fingerprints and the appearance.
- Passwords and tokens only when the user ticks them. SSH keys and their passphrases never.
- Importing shows what is new and what differs first, removes nothing, and can be undone until the app closes.

### Restore
- Validate backup format and schema version.
- Create a pre-restore backup of the current database.
- Restore to a temporary path, validate integrity, then atomically replace where platform semantics permit.
- Never overwrite a live database without coordinating active connections.

### Default retention proposal
| Data | Default |
|---|---|
| Server profiles and groups | Until user deletes |
| Workspaces and settings | Until user deletes |
| Connection history | 30 days |
| Transfer metadata | 30 days |
| Host trust records | Until user revokes/deletes |
| Command snippets | Until user deletes |

Retention periods must be configurable. Clearing history should not silently delete trusted host keys or server profiles.

## 12. Seed Data

Create a default workspace on first launch:

```sql
INSERT INTO workspaces (
  id, name, is_default, created_at, updated_at
) VALUES (
  '00000000-0000-4000-8000-000000000001',
  'My Workspace', 1, 0, 0
);
```

Seed settings using application code with the current timestamp:

```json
{
  "appearance": { "theme": "system", "accent": "teal" },
  "terminal": {
    "fontSize": 13,
    "fontFamily": "JetBrains Mono",
    "cursorBlink": true
  },
  "connection": { "defaultPort": 22, "connectTimeout": 15 },
  "security": {
    "verifyHostKey": true,
    "rememberCredentials": true
  }
}
```

The seed values are defaults, not hard-coded user preferences after first launch.

## 13. Security Requirements

| ID | Requirement | Priority |
|---|---|---|
| DB-SEC-001 | Never store passwords in SQLite | Critical |
| DB-SEC-002 | Never store private key content in SQLite | Critical |
| DB-SEC-003 | Store secret material through OS vault | Critical |
| DB-SEC-004 | Enable foreign key enforcement | High |
| DB-SEC-005 | Validate JSON syntax and schema | High |
| DB-SEC-006 | Validate paths at operation boundary | High |
| DB-SEC-007 | Restrict database file permissions | Critical |
| DB-SEC-008 | Redact secrets from logs and errors | Critical |
| DB-SEC-009 | Treat backups as sensitive metadata | High |
| DB-SEC-010 | Verify migration integrity | High |

## 14. Performance and Reliability

- Use a small SQLx pool appropriate for a desktop application; begin with a conservative pool size and benchmark.
- Keep transactions short.
- Add indexes for actual filter/sort patterns; avoid speculative indexes.
- Paginate history and transfer lists.
- Do not store terminal output in SQLite.
- Avoid high-frequency writes for progress updates; throttle and batch transfer metadata updates.
- Handle `SQLITE_BUSY` with bounded retry and cancellation.
- Run integrity checks in maintenance or recovery workflows rather than on every UI interaction.

## 15. Acceptance Criteria

| ID | Criterion | Expected result |
|---|---|---|
| DB-AC-001 | First launch | Database and default workspace created |
| DB-AC-002 | Migration | Versioned migrations apply deterministically |
| DB-AC-003 | Server CRUD | Create, read, update and delete work |
| DB-AC-004 | Groups and tags | Hierarchy and many-to-many tags work |
| DB-AC-005 | Host trust | Unknown, trusted, changed and revoked keys are distinguished |
| DB-AC-006 | Workspace | Layout restores as disconnected placeholders |
| DB-AC-007 | Settings | Typed settings are validated |
| DB-AC-008 | History | Metadata is recorded without command content |
| DB-AC-009 | Transfer | Transfer lifecycle metadata is persisted |
| DB-AC-010 | Credential boundary | No secret material appears in SQLite |
| DB-AC-011 | Transactions | Related writes roll back together |
| DB-AC-012 | Backup | Backup and restore pass integrity validation |
| DB-AC-013 | Retention | Expired history can be pruned |
| DB-AC-014 | Cross-platform | Schema and migrations work on all target OSes |
| DB-AC-015 | Recovery | Migration and database errors are actionable |

## 16. Implementation Checklist

- [ ] Add SQLx and SQLite dependencies
- [ ] Configure database path per OS
- [ ] Implement connection pool and pragmas
- [ ] Add initial migration
- [ ] Add repository interfaces and implementations
- [ ] Add UUID and timestamp utilities
- [ ] Implement server/group/tag repositories
- [ ] Implement host trust repository
- [ ] Implement workspace/settings repositories
- [ ] Implement history/transfer/snippet repositories
- [ ] Implement credential-reference coordination
- [ ] Implement backup and restore
- [ ] Add migration upgrade tests
- [ ] Add repository integration tests
- [ ] Test Windows, macOS and Linux

## 17. Open Engineering Decisions

Before production release, confirm:
1. Exact SQLx version and compile-time query strategy.
2. Whether Linux Secret Service is available in the supported packaging environments.
3. Backup encryption and recovery-key UX.
4. Canonicalization rules for hostnames and IPv6 host identities.
5. Whether transfer paths should be retained in history by default or redacted.
6. Whether group membership is single-parent (current schema) or multi-group (future join table).
