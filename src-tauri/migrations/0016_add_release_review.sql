-- Set for a setup that came from a backup file, until the user has read its commands here.
ALTER TABLE release_apps ADD COLUMN needs_review INTEGER NOT NULL DEFAULT 0 CHECK (needs_review IN (0, 1));
