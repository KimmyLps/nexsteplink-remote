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
