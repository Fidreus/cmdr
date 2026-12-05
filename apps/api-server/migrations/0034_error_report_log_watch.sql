-- `error_reports.log_watch`: the report's `logWatch` section, re-checked at intake (`src/log-watch.ts`):
-- call sites that tripped the app's log-storm watchdog, and per-target counts of third-party `error`
-- lines. Code locations and numbers only, never log text. JSON, NULL when the report carried none
-- (older clients, or a session with no storm and no third-party error). Deleted with the row at 90
-- days. Additive, so a Worker from before this migration keeps writing correct rows.

ALTER TABLE error_reports ADD COLUMN log_watch TEXT;
