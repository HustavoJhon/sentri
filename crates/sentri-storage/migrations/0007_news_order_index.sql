-- News is listed by publication date (`push_order`). This index returns it
-- already in that order, so "latest news" stops after the first rows instead
-- of sorting every story. Only adds an index; no data changes.
CREATE INDEX IF NOT EXISTS idx_opportunities_content_published
    ON opportunities (content_kind, COALESCE(published_at, discovered_at) DESC, id DESC);
