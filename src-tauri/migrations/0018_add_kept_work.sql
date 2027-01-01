-- Servers whose terminals go on through a dropped connection.
ALTER TABLE servers ADD COLUMN keeps_work INTEGER NOT NULL DEFAULT 0 CHECK (keeps_work IN (0, 1));

-- Servers where work was left running, to look at when the app starts. What ran there isn't kept.
CREATE TABLE left_work (
  server_id TEXT NOT NULL PRIMARY KEY,
  FOREIGN KEY (server_id) REFERENCES servers(id) ON DELETE CASCADE
);
