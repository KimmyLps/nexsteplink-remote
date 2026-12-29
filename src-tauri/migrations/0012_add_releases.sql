-- Rancher and releases. None of it is in NR-DB-002.
-- The token is in the operating system's vault; only its reference is here.
CREATE TABLE ranchers (
  id TEXT PRIMARY KEY NOT NULL,
  address TEXT NOT NULL UNIQUE,
  token_ref TEXT,
  token_expires_at TEXT,
  trusted_fingerprint TEXT,
  trusted_issuer BLOB,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);

-- A namespace that isn't here counts as Production.
CREATE TABLE namespace_environments (
  rancher_id TEXT NOT NULL,
  cluster TEXT NOT NULL,
  namespace TEXT NOT NULL,
  environment TEXT NOT NULL,
  PRIMARY KEY (rancher_id, cluster, namespace),
  FOREIGN KEY (rancher_id) REFERENCES ranchers(id) ON DELETE CASCADE,
  CHECK (environment IN ('production','staging','development'))
);

CREATE TABLE release_apps (
  id TEXT PRIMARY KEY NOT NULL,
  name TEXT NOT NULL,
  server_id TEXT,
  share_id TEXT UNIQUE,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  FOREIGN KEY (server_id) REFERENCES servers(id) ON DELETE SET NULL
);
CREATE INDEX idx_release_apps_server ON release_apps(server_id);

-- One environment of an app, with a build of its own.
CREATE TABLE release_tracks (
  id TEXT PRIMARY KEY NOT NULL,
  app_id TEXT NOT NULL,
  position INTEGER NOT NULL,
  name TEXT NOT NULL,
  folder TEXT NOT NULL,
  branch TEXT NOT NULL,
  image TEXT NOT NULL,
  tag_rule TEXT NOT NULL,
  compare_json TEXT NOT NULL,
  steps_json TEXT NOT NULL,
  FOREIGN KEY (app_id) REFERENCES release_apps(id) ON DELETE CASCADE,
  CHECK (json_valid(compare_json)),
  CHECK (json_valid(steps_json))
);
CREATE INDEX idx_release_tracks_app ON release_tracks(app_id, position);

CREATE TABLE releases (
  id TEXT PRIMARY KEY NOT NULL,
  track_id TEXT NOT NULL,
  tag TEXT NOT NULL,
  commit_id TEXT,
  outcome TEXT NOT NULL,
  changes_json TEXT NOT NULL,
  released_at INTEGER NOT NULL,
  FOREIGN KEY (track_id) REFERENCES release_tracks(id) ON DELETE CASCADE,
  CHECK (outcome IN ('partial','released','rolledBack')),
  CHECK (json_valid(changes_json))
);
CREATE INDEX idx_releases_track ON releases(track_id, released_at);
