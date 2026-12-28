CREATE TABLE workspaces (
  id TEXT PRIMARY KEY NOT NULL,
  name TEXT NOT NULL,
  is_default INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  CHECK (length(trim(name)) > 0),
  CHECK (is_default IN (0,1))
);
CREATE UNIQUE INDEX uq_workspaces_default
  ON workspaces(is_default) WHERE is_default = 1;

CREATE TABLE workspace_tabs (
  id TEXT PRIMARY KEY NOT NULL,
  workspace_id TEXT NOT NULL,
  server_id TEXT,
  tab_type TEXT NOT NULL,
  title TEXT NOT NULL,
  sort_order INTEGER NOT NULL DEFAULT 0,
  config_json TEXT NOT NULL DEFAULT '{}',
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  FOREIGN KEY (workspace_id) REFERENCES workspaces(id) ON DELETE CASCADE,
  FOREIGN KEY (server_id) REFERENCES servers(id) ON DELETE SET NULL,
  CHECK (tab_type IN ('terminal','sftp','monitoring','local_terminal')),
  CHECK (json_valid(config_json))
);
CREATE INDEX idx_workspace_tabs_workspace
  ON workspace_tabs(workspace_id, sort_order);

INSERT INTO workspaces (id, name, is_default, created_at, updated_at)
VALUES ('00000000-0000-4000-8000-000000000001', 'My Workspace', 1, 0, 0);
