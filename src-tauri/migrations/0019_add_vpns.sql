-- VPNs that exist inside the app only. Not in NR-DB-002.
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
