ALTER TABLE pv_alert_outbox ADD COLUMN recovery BOOLEAN NOT NULL DEFAULT FALSE;
UPDATE pv_alert_outbox SET recovery = TRUE WHERE subject LIKE '[smalog] Recovery - %';
