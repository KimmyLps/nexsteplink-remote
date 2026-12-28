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
