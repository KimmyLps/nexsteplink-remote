-- The server that this one is reached through. Not in NR-DB-002.
-- Deferred, so that an import can add both in any order.
ALTER TABLE servers ADD COLUMN jump_server_id TEXT REFERENCES servers(id) DEFERRABLE INITIALLY DEFERRED;
CREATE INDEX idx_servers_jump ON servers(jump_server_id);
