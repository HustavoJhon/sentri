-- GitHub "My Projects": your repositories, what their analysis found, daily
-- counters (so growth is measured, never guessed) and the sync state.
-- Public metadata only; tokens are never stored here.

CREATE TABLE github_repos (
    id             INTEGER PRIMARY KEY,   -- GitHub's repository id (stable across renames)
    account        TEXT    NOT NULL,      -- lowercase login it was listed for
    full_name      TEXT    NOT NULL,
    repo           TEXT    NOT NULL,      -- metadata from the listing, JSON
    pushed_at      INTEGER,
    analysis       TEXT,                  -- languages, technologies, releases…, JSON
    analyzed_at    INTEGER,
    listed_at      INTEGER NOT NULL,      -- last time a listing included it
    missing_since  INTEGER                -- no longer listed (kept, never deleted)
);
CREATE INDEX idx_github_repos_account ON github_repos (account);

CREATE TABLE github_repo_snapshots (
    repo_id      INTEGER NOT NULL REFERENCES github_repos (id) ON DELETE CASCADE,
    day          TEXT    NOT NULL,        -- YYYY-MM-DD (UTC)
    stars        INTEGER NOT NULL,
    forks        INTEGER NOT NULL,
    open_issues  INTEGER NOT NULL,
    PRIMARY KEY (repo_id, day)
) WITHOUT ROWID;

-- One row per account: when it was last listed and analyzed, the last
-- rate-limit headers seen and back-off after failures.
CREATE TABLE github_sync (
    account               TEXT PRIMARY KEY,
    listed_at             INTEGER,
    analyzed_at           INTEGER,
    rate_limit            INTEGER,
    rate_remaining        INTEGER,
    rate_reset_at         INTEGER,
    last_error            TEXT,
    last_error_at         INTEGER,
    consecutive_failures  INTEGER NOT NULL DEFAULT 0,
    next_attempt_at       INTEGER
);

-- HTTP validators per API URL, for conditional requests.
CREATE TABLE github_http_cache (
    url            TEXT PRIMARY KEY,
    etag           TEXT,
    last_modified  TEXT,
    checked_at     INTEGER NOT NULL
);
