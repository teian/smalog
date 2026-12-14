CREATE TABLE pv_alert_rules (
    rule_key TEXT PRIMARY KEY NOT NULL,
    active BOOLEAN NOT NULL DEFAULT FALSE
);

CREATE TABLE pv_alert_outbox (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    rule_key TEXT NOT NULL REFERENCES pv_alert_rules(rule_key) ON DELETE CASCADE,
    recipient TEXT NOT NULL,
    subject TEXT NOT NULL,
    body TEXT NOT NULL,
    queued_at BIGINT NOT NULL,
    retry_at BIGINT NOT NULL,
    attempts INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX pv_alert_outbox_due ON pv_alert_outbox(retry_at, id);
CREATE INDEX pv_alert_outbox_order ON pv_alert_outbox(rule_key, recipient, id);
