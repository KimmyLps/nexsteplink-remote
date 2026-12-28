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
