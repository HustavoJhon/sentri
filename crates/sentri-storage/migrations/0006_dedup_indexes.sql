-- Indexes for the duplicate checks run on every insert. Without them each
-- new item read the whole table twice. Only adds indexes; no data changes.

-- The same event from another directory (`find_same_event`).
CREATE INDEX IF NOT EXISTS idx_opportunities_starts
    ON opportunities (starts_at) WHERE starts_at IS NOT NULL;

-- The same source item seen before under another URL.
CREATE INDEX IF NOT EXISTS idx_opportunity_sightings_external
    ON opportunity_sightings (source_name, external_id) WHERE external_id IS NOT NULL;
