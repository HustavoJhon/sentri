-- Full-text search index over opportunities and news (SQLite FTS5).
--
-- Contentless: the index keeps only tokens, not a second copy of the text,
-- and rows are addressed by the opportunity id (rowid). `contentless_delete`
-- lets a row be replaced or removed when its opportunity changes.
--
-- Tokenizer: Unicode-aware, accent-insensitive ("Perú" = "peru"); `+` and
-- `#` stay inside words so "C++" and "C#" are searchable. Prefix indexes
-- for 2 and 3 characters keep search-as-you-type fast.
CREATE VIRTUAL TABLE opportunity_search USING fts5(
    title,
    body,       -- summary and requirements
    org,        -- company / organization / author
    place,      -- location, country and where candidates may work from
    category,   -- category and content kind
    tags,
    source,     -- connector name and kind
    content = '',
    contentless_delete = 1,
    tokenize = "unicode61 remove_diacritics 2 tokenchars '+#'",
    prefix = '2 3'
);

-- Every write path (collection, manual edits, reclassification) goes through
-- these triggers, so the index never needs application code to stay current.
-- Updates re-index only when an indexed column actually changed: collection
-- rewrites rows with the same values on every run.
CREATE TRIGGER opportunity_search_insert AFTER INSERT ON opportunities BEGIN
    INSERT OR REPLACE INTO opportunity_search
        (rowid, title, body, org, place, category, tags, source)
    SELECT o.id, o.title,
           COALESCE(o.summary, '') || ' ' || COALESCE(o.requirements, ''),
           COALESCE(o.author_name, '') || ' ' || COALESCE(o.author_handle, ''),
           COALESCE(o.location, '') || ' ' || COALESCE(o.country, '') || ' ' || COALESCE(o.work_from, ''),
           o.category || ' ' || o.content_kind,
           (SELECT GROUP_CONCAT(t.tag, ' ') FROM opportunity_tags t WHERE t.opportunity_id = o.id),
           o.source_name || ' ' || o.source_kind
    FROM opportunities o WHERE o.id = new.id;
END;

CREATE TRIGGER opportunity_search_update AFTER UPDATE OF
    title, summary, requirements, author_name, author_handle, location, country,
    work_from, category, content_kind, source_name, source_kind
ON opportunities
WHEN old.title IS NOT new.title OR old.summary IS NOT new.summary
  OR old.requirements IS NOT new.requirements OR old.author_name IS NOT new.author_name
  OR old.author_handle IS NOT new.author_handle OR old.location IS NOT new.location
  OR old.country IS NOT new.country OR old.work_from IS NOT new.work_from
  OR old.category IS NOT new.category OR old.content_kind IS NOT new.content_kind
  OR old.source_name IS NOT new.source_name OR old.source_kind IS NOT new.source_kind
BEGIN
    INSERT OR REPLACE INTO opportunity_search
        (rowid, title, body, org, place, category, tags, source)
    SELECT o.id, o.title,
           COALESCE(o.summary, '') || ' ' || COALESCE(o.requirements, ''),
           COALESCE(o.author_name, '') || ' ' || COALESCE(o.author_handle, ''),
           COALESCE(o.location, '') || ' ' || COALESCE(o.country, '') || ' ' || COALESCE(o.work_from, ''),
           o.category || ' ' || o.content_kind,
           (SELECT GROUP_CONCAT(t.tag, ' ') FROM opportunity_tags t WHERE t.opportunity_id = o.id),
           o.source_name || ' ' || o.source_kind
    FROM opportunities o WHERE o.id = new.id;
END;

CREATE TRIGGER opportunity_search_delete AFTER DELETE ON opportunities BEGIN
    DELETE FROM opportunity_search WHERE rowid = old.id;
END;

-- Tags live in their own table: re-index the opportunity when they change.
-- (After a cascade delete the SELECT finds nothing and nothing is written.)
CREATE TRIGGER opportunity_search_tag_insert AFTER INSERT ON opportunity_tags BEGIN
    INSERT OR REPLACE INTO opportunity_search
        (rowid, title, body, org, place, category, tags, source)
    SELECT o.id, o.title,
           COALESCE(o.summary, '') || ' ' || COALESCE(o.requirements, ''),
           COALESCE(o.author_name, '') || ' ' || COALESCE(o.author_handle, ''),
           COALESCE(o.location, '') || ' ' || COALESCE(o.country, '') || ' ' || COALESCE(o.work_from, ''),
           o.category || ' ' || o.content_kind,
           (SELECT GROUP_CONCAT(t.tag, ' ') FROM opportunity_tags t WHERE t.opportunity_id = o.id),
           o.source_name || ' ' || o.source_kind
    FROM opportunities o WHERE o.id = new.opportunity_id;
END;

CREATE TRIGGER opportunity_search_tag_delete AFTER DELETE ON opportunity_tags BEGIN
    INSERT OR REPLACE INTO opportunity_search
        (rowid, title, body, org, place, category, tags, source)
    SELECT o.id, o.title,
           COALESCE(o.summary, '') || ' ' || COALESCE(o.requirements, ''),
           COALESCE(o.author_name, '') || ' ' || COALESCE(o.author_handle, ''),
           COALESCE(o.location, '') || ' ' || COALESCE(o.country, '') || ' ' || COALESCE(o.work_from, ''),
           o.category || ' ' || o.content_kind,
           (SELECT GROUP_CONCAT(t.tag, ' ') FROM opportunity_tags t WHERE t.opportunity_id = o.id),
           o.source_name || ' ' || o.source_kind
    FROM opportunities o WHERE o.id = old.opportunity_id;
END;

-- Index what existing databases already hold (once).
INSERT INTO opportunity_search (rowid, title, body, org, place, category, tags, source)
SELECT o.id, o.title,
       COALESCE(o.summary, '') || ' ' || COALESCE(o.requirements, ''),
       COALESCE(o.author_name, '') || ' ' || COALESCE(o.author_handle, ''),
       COALESCE(o.location, '') || ' ' || COALESCE(o.country, '') || ' ' || COALESCE(o.work_from, ''),
       o.category || ' ' || o.content_kind,
       (SELECT GROUP_CONCAT(t.tag, ' ') FROM opportunity_tags t WHERE t.opportunity_id = o.id),
       o.source_name || ' ' || o.source_kind
FROM opportunities o;
