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
