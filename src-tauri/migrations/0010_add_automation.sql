-- Commands on connecting, saved tunnels and folder pairs. None of it is in NR-DB-002.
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
