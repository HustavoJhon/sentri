-- Phase 5: GitHub Intelligence and opportunity matching.
-- Only new tables: nothing existing is changed or removed.

-- What you leave out of the analysis: one of your repositories (`repo`,
-- lowercase owner/name) or a technology wrongly detected (`tech`, its id).
CREATE TABLE github_exclusions (
    account     TEXT    NOT NULL,      -- lowercase login
    kind        TEXT    NOT NULL CHECK (kind IN ('repo', 'tech')),
    key         TEXT    NOT NULL,
    created_at  INTEGER NOT NULL,
    PRIMARY KEY (account, kind, key)
) WITHOUT ROWID;

-- The technology profile the feed matches (tiers, words, projects), JSON,
-- rebuilt after each sync and each change of exclusions so ranking reads
-- one row and works offline. No token, no repository contents.
CREATE TABLE github_match_profile (
    account   TEXT    PRIMARY KEY,
    profile   TEXT    NOT NULL,
    built_at  INTEGER NOT NULL
);
