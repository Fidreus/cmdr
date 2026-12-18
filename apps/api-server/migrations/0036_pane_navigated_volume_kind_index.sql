-- `/admin/feature-usage` counts `pane_navigated` only into some volume kinds (archive, SMB, MTP, ...), and about 80% of
-- those events are `local`, which counts toward nothing. Through `idx_analytics_event_event_occurred` the query read
-- every one of them (264,000 rows per 30-day window on production, 2026-12-18), enough that the dashboard report's
-- parallel reads tipped D1 into "DB is overloaded". This partial expression index lets the query read only the kinds it
-- counts. `featureUsageSql` names it with `INDEXED BY`, and its expression must stay byte-identical to the query's.
CREATE INDEX idx_analytics_event_pane_navigated_volume_kind
    ON analytics_event(json_extract(properties_json, '$.volume_kind'), occurred_at)
    WHERE event = 'pane_navigated';
