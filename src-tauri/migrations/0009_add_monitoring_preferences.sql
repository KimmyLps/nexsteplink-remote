-- NR-DB-002 allows readings every 5 seconds at the fastest and has a metrics_json column. The
-- approved design goes down to 2 seconds and always reads everything.
CREATE TABLE monitoring_preferences (
  server_id TEXT PRIMARY KEY NOT NULL,
  enabled INTEGER NOT NULL DEFAULT 0,
  interval_seconds INTEGER NOT NULL DEFAULT 5,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  FOREIGN KEY (server_id) REFERENCES servers(id) ON DELETE CASCADE,
  CHECK (enabled IN (0,1)),
  CHECK (interval_seconds BETWEEN 2 AND 3600)
);
