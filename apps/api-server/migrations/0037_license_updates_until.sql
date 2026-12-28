-- Until when a license's updates run, one window per license (`src/licensing/update-window.ts`).
--
-- `YYYY-MM-DD`: the last UTC day covered. NULL: updates forever. 'unset': nobody wrote a window, so
-- readers derive the default, a year from the issue date or a longer term.
--
-- The default is 'unset' and not NULL because the previous Worker keeps serving between this
-- migration and the deploy, and its INSERTs don't name this column. With a NULL default, a purchase
-- landing in that gap would silently get updates forever.
ALTER TABLE license_issuance ADD COLUMN updates_until TEXT DEFAULT 'unset';

-- The exempt hand-issued licenses. Their email promised "valid forever, with no renewal". It's
-- `claimed_at` (when we handed the license out) and not `issued_at`, which can be backdated.
--
-- A later reissue of an exempt license is only recognizable by its note, which is free text. So this
-- errs towards the customer: any mention of "grandfather" or "forever" counts, "not grandfathered" included.
-- David then checks every hand-issued license and corrects it one by one (`scripts/license-windows.js`).
UPDATE license_issuance
SET updates_until = NULL
WHERE source = 'manual'
  AND (claimed_at < '2026-12-15' OR note LIKE '%grandfather%' OR note LIKE '%forever%');

-- Everything else that was issued: a year, or the license's own term where that runs longer. Exempt
-- rows are NULL by now, so `= 'unset'` skips them. `date()` answers NULL for a date it can't read,
-- which would mean "forever" here, so such a row stays 'unset', like one that was never issued.
UPDATE license_issuance
SET updates_until = CASE
    WHEN date(expires_at) > date(issued_at, '+1 year') THEN date(expires_at)
    ELSE date(issued_at, '+1 year')
  END
WHERE updates_until = 'unset'
  AND date(issued_at, '+1 year') IS NOT NULL;
