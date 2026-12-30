-- Logs that the user reads together. The lines themselves are never stored.
CREATE TABLE log_sets (
  id TEXT PRIMARY KEY NOT NULL,
  name TEXT NOT NULL,
  places_json TEXT NOT NULL CHECK (json_valid(places_json)),
  created_at INTEGER NOT NULL
);
