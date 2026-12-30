-- Another account of the build machine that does the work of a release: {"with","user"}.
ALTER TABLE release_apps ADD COLUMN run_as_json TEXT CHECK (run_as_json IS NULL OR json_valid(run_as_json));

-- Answers to sign-in questions that the user chose to keep.
-- The answer is in the operating system's vault; only its reference is here.
CREATE TABLE release_logins (
  id TEXT PRIMARY KEY NOT NULL,
  server_id TEXT NOT NULL,
  asker TEXT NOT NULL,
  question TEXT NOT NULL,
  secret_ref TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  UNIQUE (server_id, asker, question),
  FOREIGN KEY (server_id) REFERENCES servers(id) ON DELETE CASCADE
);
