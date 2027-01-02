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
