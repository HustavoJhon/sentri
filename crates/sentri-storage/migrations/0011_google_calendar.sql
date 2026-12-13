-- Phase 4: Google Calendar. Only adds columns and tables; existing entries
-- keep working as local entries. No OAuth token is ever stored here.

-- An entry can now be local, imported from Google, or local and published.
ALTER TABLE calendar_entries ADD COLUMN location TEXT;
-- IANA zone the times were written in (NULL: the system zone).
ALTER TABLE calendar_entries ADD COLUMN time_zone TEXT;
ALTER TABLE calendar_entries ADD COLUMN origin TEXT NOT NULL DEFAULT 'local'
    CHECK (origin IN ('local', 'google'));
ALTER TABLE calendar_entries ADD COLUMN google_calendar_id TEXT;
ALTER TABLE calendar_entries ADD COLUMN google_etag TEXT;
ALTER TABLE calendar_entries ADD COLUMN google_updated INTEGER;
ALTER TABLE calendar_entries ADD COLUMN html_link TEXT;
ALTER TABLE calendar_entries ADD COLUMN google_status TEXT;
ALTER TABLE calendar_entries ADD COLUMN recurring_event_id TEXT;
-- 0 for invitations organized by someone else: SENTRI never edits them.
ALTER TABLE calendar_entries ADD COLUMN google_editable INTEGER NOT NULL DEFAULT 1;
ALTER TABLE calendar_entries ADD COLUMN sync_state TEXT NOT NULL DEFAULT 'local'
    CHECK (sync_state IN ('local', 'synced', 'modified', 'conflict', 'remote_deleted'));
-- The fields as last seen in Google (JSON), to tell which side changed.
ALTER TABLE calendar_entries ADD COLUMN google_snapshot TEXT;
-- 'confirmed' (from the source) or 'user' (typed by you); NULL for personal.
ALTER TABLE calendar_entries ADD COLUMN date_source TEXT
    CHECK (date_source IS NULL OR date_source IN ('confirmed', 'user'));
-- Deleted here but still in Google: kept so a sync does not bring it back.
ALTER TABLE calendar_entries ADD COLUMN hidden INTEGER NOT NULL DEFAULT 0;

-- Dates scheduled from opportunities so far came from their source.
UPDATE calendar_entries SET date_source = 'confirmed' WHERE opportunity_id IS NOT NULL;

CREATE INDEX calendar_entries_google ON calendar_entries (google_calendar_id)
    WHERE google_calendar_id IS NOT NULL;
CREATE INDEX calendar_entries_pending ON calendar_entries (sync_state)
    WHERE sync_state IN ('modified', 'conflict', 'remote_deleted');

-- Sync state per Google calendar (only the primary one for now).
CREATE TABLE google_calendars (
    calendar_id     TEXT PRIMARY KEY,
    time_zone       TEXT,
    -- Cursor of the incremental sync; not a credential.
    sync_token      TEXT,
    window_from     INTEGER,
    window_to       INTEGER,
    last_attempt_at INTEGER,
    last_success_at INTEGER,
    last_error      TEXT,
    failures        INTEGER NOT NULL DEFAULT 0,
    retry_at        INTEGER
);

-- The Google version of an entry changed on both sides, kept until you
-- choose field by field.
CREATE TABLE calendar_conflicts (
    entry_id       INTEGER PRIMARY KEY REFERENCES calendar_entries (id) ON DELETE CASCADE,
    remote         TEXT NOT NULL,
    remote_etag    TEXT,
    remote_updated INTEGER,
    detected_at    INTEGER NOT NULL
);

-- Small per-installation values (e.g. the id used for idempotent publishing).
CREATE TABLE app_meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
