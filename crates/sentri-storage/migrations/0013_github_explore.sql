-- GitHub › Explore: the last lists read for an account (GitHub Trending and
-- projects similar to yours). A cache: each sync replaces them.
CREATE TABLE github_explore (
    account     TEXT    NOT NULL,      -- lowercase login
    list        TEXT    NOT NULL CHECK (list IN ('trending', 'found')),
    payload     TEXT    NOT NULL,      -- projects, JSON
    fetched_at  INTEGER NOT NULL,
    PRIMARY KEY (account, list)
) WITHOUT ROWID;
