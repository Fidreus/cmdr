-- The Renovate PRs in `getcmdr/cmdr` that `renovate-prs.ts` last saw as stuck (open more than three days, or `CI OK`
-- red), one row per PR while it stays stuck; the row goes when the PR closes or comes unstuck. The three-hour digest
-- mails a row while `notified_at` is NULL (it just got stuck) or a day old (the daily reminder), then stamps it.
-- No personal data: a PR number, its title and link, check names, a CI state, and times.
CREATE TABLE stuck_renovate_prs (
    pr_number INTEGER PRIMARY KEY,
    title TEXT NOT NULL,
    url TEXT NOT NULL,
    opened_at TEXT NOT NULL,
    -- `green`, `red`, or `pending` (running, or not reported yet).
    ci_ok TEXT NOT NULL,
    -- A JSON array of the failing checks' names.
    failing_checks TEXT NOT NULL,
    stuck_since TEXT NOT NULL,
    checked_at TEXT NOT NULL,
    notified_at TEXT
);
