-- GitHub "Open Source" and "Contributions": projects you star or follow,
-- their activity, issues open for contributors and your own notes and
-- choices about them. Public metadata only; tokens are never stored here.
-- Your own repositories stay in github_repos (0009) and are not copied.

-- Other people's repositories SENTRI knows: starred, followed, or seen in
-- issue search.
CREATE TABLE github_oss_repos (
    id           INTEGER PRIMARY KEY,   -- GitHub's repository id
    full_name    TEXT    NOT NULL,
    repo         TEXT    NOT NULL,      -- metadata, JSON
    pushed_at    INTEGER,
    activity     TEXT,                  -- releases, commits, recent issues/PRs, JSON
    activity_at  INTEGER,
    fetched_at   INTEGER NOT NULL
);
CREATE INDEX idx_github_oss_repos_name ON github_oss_repos (full_name COLLATE NOCASE);

-- Which of them an account stars (from GitHub's public star list).
CREATE TABLE github_stars (
    account        TEXT    NOT NULL,     -- lowercase login
    repo_id        INTEGER NOT NULL REFERENCES github_oss_repos (id) ON DELETE CASCADE,
    starred_at     INTEGER,
    listed_at      INTEGER NOT NULL,
    missing_since  INTEGER,             -- star removed on GitHub (kept)
    PRIMARY KEY (account, repo_id)
) WITHOUT ROWID;

-- Your choices about a project, only in SENTRI (GitHub stars untouched).
CREATE TABLE github_tracking (
    repo_id     INTEGER PRIMARY KEY,
    full_name   TEXT    NOT NULL,
    state       TEXT CHECK (state IN ('following', 'ignored')),
    note        TEXT,
    updated_at  INTEGER NOT NULL
);

-- Issues found by issue search (a cache: unmarked ones are pruned).
CREATE TABLE github_issues (
    id             INTEGER PRIMARY KEY,  -- GitHub's issue id
    repo           TEXT    NOT NULL,     -- owner/name
    issue          TEXT    NOT NULL,     -- sanitized issue, JSON
    language       TEXT,                 -- language: of the search that found it
    updated_at     INTEGER,
    first_seen_at  INTEGER NOT NULL,
    last_seen_at   INTEGER NOT NULL
);
CREATE INDEX idx_github_issues_seen ON github_issues (last_seen_at);
CREATE INDEX idx_github_issues_repo ON github_issues (repo COLLATE NOCASE);

-- Your choices about an issue (kept when the issue leaves the cache).
CREATE TABLE github_issue_marks (
    issue_id    INTEGER PRIMARY KEY,
    state       TEXT CHECK (state IN ('saved', 'dismissed')),
    note        TEXT,
    updated_at  INTEGER NOT NULL
);

-- Sync state per account and resource ('stars', 'activity', 'issues'):
-- when it last ran, back-off after failures, and the quota of resources
-- GitHub counts apart (search). The core quota stays in github_sync.
CREATE TABLE github_sync_resources (
    account               TEXT NOT NULL,
    resource              TEXT NOT NULL,
    synced_at             INTEGER,
    last_error            TEXT,
    last_error_at         INTEGER,
    consecutive_failures  INTEGER NOT NULL DEFAULT 0,
    next_attempt_at       INTEGER,
    rate_limit            INTEGER,
    rate_remaining        INTEGER,
    rate_reset_at         INTEGER,
    PRIMARY KEY (account, resource)
) WITHOUT ROWID;
