-- Error signatures: which kind of error a report is about, how often each kind has come, and how many full
-- reports one install has sent today (`src/error-signatures.ts`). Additive, so a Worker from before this
-- migration keeps writing correct rows, and one from after it stores every report while the tables are missing.

-- One row per kind of error. A signature hashes constants from Cmdr's public source (a log target and a message
-- template), so nothing here is about a person. `status` moves on from 'new' when a release or David says so:
-- 'known', 'fixed' (in the version `fixed_in` names), or 'ignored'. Kinds that never got a card go 90 days
-- after they were last seen, since anyone can post a made-up signature.
CREATE TABLE error_signatures (
    signature TEXT PRIMARY KEY,      -- e_ plus 10 hex characters
    status TEXT NOT NULL DEFAULT 'new' CHECK (status IN ('new', 'known', 'fixed', 'ignored')),
    fixed_in TEXT,                   -- the app version that fixed it, NULL unless `status` is 'fixed'
    first_seen TEXT NOT NULL,        -- yyyy-mm-dd hh:mm:ss, UTC
    last_seen TEXT NOT NULL,
    reports INTEGER NOT NULL,        -- reports that held it, the ones past a day's limit included
    errors INTEGER NOT NULL,         -- times it was raised across those reports
    issue_number INTEGER             -- its card in the reports repo, NULL until one is filed
);

-- One row per automatic report of one install and UTC day, stored or only counted: what the limits are read from,
-- and what keeps a report sent twice from counting twice. `install_key` is a keyed hash that changes every day, so
-- rows of two days can't be joined. The daily sweep deletes every row from before yesterday.
CREATE TABLE error_report_allowance (
    install_key TEXT NOT NULL,
    short_id TEXT NOT NULL,          -- ERR-XXXXX
    day TEXT NOT NULL,               -- yyyy-mm-dd, UTC
    signatures TEXT NOT NULL,        -- JSON array of the report's signatures
    stored INTEGER NOT NULL,         -- 1 = a full report, 0 = only counted
    r2_key TEXT,                     -- set once the bundle and its outbox row are in
    PRIMARY KEY (install_key, short_id)
) WITHOUT ROWID;

-- The report's signatures with their counts, as JSON, for the card. NULL for older clients and hand-written reports.
-- Deleted with the row at 90 days.
ALTER TABLE error_reports ADD COLUMN signatures TEXT;
