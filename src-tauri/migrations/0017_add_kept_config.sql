-- Differences between two environments that the user has looked at and accepted.
-- The mark changes when a value does. It holds no value, and nothing of a secret.
CREATE TABLE kept_config (
  app_id TEXT NOT NULL,
  place TEXT NOT NULL,
  row_name TEXT NOT NULL,
  mark TEXT NOT NULL,
  PRIMARY KEY (app_id, place, row_name),
  FOREIGN KEY (app_id) REFERENCES release_apps(id) ON DELETE CASCADE
);
