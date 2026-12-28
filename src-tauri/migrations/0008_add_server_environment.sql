-- Not in NR-DB-002: the approved design colours every server by environment and asks before
-- running anything on Production, so this is a checked column rather than a free-form tag.
ALTER TABLE servers ADD COLUMN environment TEXT NOT NULL DEFAULT 'development'
  CHECK (environment IN ('production','staging','development'));
ALTER TABLE servers ADD COLUMN is_pinned INTEGER NOT NULL DEFAULT 0
  CHECK (is_pinned IN (0,1));
