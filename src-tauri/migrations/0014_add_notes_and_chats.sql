-- What the user was told about, newest hundred only.
CREATE TABLE notes (
  id TEXT PRIMARY KEY NOT NULL,
  kind TEXT NOT NULL,
  title TEXT NOT NULL,
  detail TEXT NOT NULL,
  target_json TEXT NOT NULL CHECK (json_valid(target_json)),
  unsent_json TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(unsent_json)),
  is_seen INTEGER NOT NULL DEFAULT 0 CHECK (is_seen IN (0, 1)),
  created_at INTEGER NOT NULL
);

-- Team chats that hear about it too.
-- The token or link is in the operating system's vault; only its reference is here.
CREATE TABLE chats (
  id TEXT PRIMARY KEY NOT NULL,
  service TEXT NOT NULL CHECK (service IN ('line', 'teams', 'slack', 'discord', 'telegram')),
  name TEXT NOT NULL,
  place TEXT,
  place_name TEXT,
  is_production_only INTEGER NOT NULL DEFAULT 0 CHECK (is_production_only IN (0, 1)),
  kinds_json TEXT NOT NULL CHECK (json_valid(kinds_json)),
  secret_ref TEXT NOT NULL,
  created_at INTEGER NOT NULL
);
