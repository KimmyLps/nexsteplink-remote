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

CREATE TABLE app_settings (
  key TEXT PRIMARY KEY NOT NULL,
  value_json TEXT NOT NULL,
  updated_at INTEGER NOT NULL,
  CHECK (json_valid(value_json))
);
