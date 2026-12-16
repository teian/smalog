ALTER TABLE inverter_daily_yields ADD COLUMN archive_backfilled SMALLINT NOT NULL DEFAULT 0
    CHECK (archive_backfilled IN (0, 1));
