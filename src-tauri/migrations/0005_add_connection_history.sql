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
