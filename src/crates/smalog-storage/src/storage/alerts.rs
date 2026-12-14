use std::collections::{HashMap, HashSet};

use super::{Db, Result};

const ALERT_INTERVAL: i64 = 24 * 60 * 60;

#[derive(sqlx::FromRow)]
pub struct AlertMail {
    pub id: i64,
    pub recipient: String,
    pub subject: String,
    pub body: String,
    pub attempts: i32,
    pub queued_at: i64,
    pub recovery: bool,
}

impl Db {
    /// Reconcile rules before starting the mail worker, including when alerts
    /// are disabled. Obsolete rules cascade to their unsent mail.
    pub async fn reconcile_alerts(&self, keys: &HashSet<String>) -> Result<HashMap<String, bool>> {
        with_pool!(self, |pool| {
            let mut tx = pool.begin().await?;
            let old: Vec<(String, bool)> =
                sqlx::query_as("SELECT rule_key, active FROM pv_alert_rules")
                    .fetch_all(&mut *tx)
                    .await?;
            let mut active = HashMap::new();
            for (key, state) in old {
                if keys.contains(&key) {
                    active.insert(key, state);
                } else {
                    sqlx::query("DELETE FROM pv_alert_rules WHERE rule_key = $1")
                        .bind(key)
                        .execute(&mut *tx)
                        .await?;
                }
            }
            for key in keys {
                sqlx::query(
                    "INSERT INTO pv_alert_rules (rule_key) VALUES ($1) ON CONFLICT DO NOTHING",
                )
                .bind(key)
                .execute(&mut *tx)
                .await?;
            }
            tx.commit().await?;
            Ok(active)
        })
    }

    pub async fn transition_alert(
        &self,
        key: &str,
        active: bool,
        recipients: &[String],
        subject: &str,
        body: &str,
        now: i64,
    ) -> Result<()> {
        with_pool!(self, |pool| {
            let mut tx = pool.begin().await?;
            let changed = sqlx::query(
                "UPDATE pv_alert_rules SET active = $1 WHERE rule_key = $2 AND active <> $1",
            )
            .bind(active)
            .bind(key)
            .execute(&mut *tx)
            .await?
            .rows_affected();
            if changed > 0 {
                for recipient in recipients {
                    // Replace queued status changes during the cooldown. Keep
                    // the first undelivered alert and any leased SMTP attempt.
                    sqlx::query(
                        "DELETE FROM pv_alert_outbox
                         WHERE rule_key = $1 AND recipient = $2 AND sent_at IS NULL
                           AND attempts = 0 AND (
                               EXISTS (
                                   SELECT 1 FROM pv_alert_outbox sent
                                   WHERE sent.rule_key = $1 AND sent.recipient = $2
                                     AND sent.sent_at IS NOT NULL
                               )
                               OR id <> (
                                   SELECT MIN(first.id) FROM pv_alert_outbox first
                                   WHERE first.rule_key = $1 AND first.recipient = $2
                                     AND first.sent_at IS NULL
                               )
                           )",
                    )
                    .bind(key)
                    .bind(recipient)
                    .execute(&mut *tx)
                    .await?;
                    sqlx::query(
                        "INSERT INTO pv_alert_outbox (rule_key, recipient, subject, body, retry_at, queued_at, recovery)
                         SELECT $1, $2, $3, $4, $5, $5, $6
                         WHERE NOT $6 OR EXISTS (
                             SELECT 1 FROM pv_alert_outbox alarm
                             WHERE alarm.rule_key = $1 AND alarm.recipient = $2 AND NOT alarm.recovery
                               AND NOT EXISTS (
                                   SELECT 1 FROM pv_alert_outbox recovery
                                   WHERE recovery.rule_key = $1 AND recovery.recipient = $2
                                     AND recovery.recovery AND recovery.id > alarm.id
                               )
                         )",
                    )
                    .bind(key)
                    .bind(recipient)
                    .bind(subject)
                    .bind(body)
                    .bind(now)
                    .bind(!active)
                    .execute(&mut *tx)
                    .await?;
                }
            }
            tx.commit().await?;
            Ok(())
        })
    }

    pub async fn claim_alert_mail(&self, now: i64) -> Result<Option<AlertMail>> {
        Ok(self.claim_alert_batch(now, now, 1).await?.pop())
    }

    /// Lease due messages for one recipient and one notification type.
    pub async fn claim_alert_batch(
        &self,
        now: i64,
        alarm_queued_before: i64,
        limit: i64,
    ) -> Result<Vec<AlertMail>> {
        with_pool!(self, |pool| {
            let mut messages: Vec<AlertMail> = sqlx::query_as(
                "WITH eligible AS (
                     SELECT m.id, m.recipient, m.recovery, m.retry_at, m.queued_at, m.attempts
                     FROM pv_alert_outbox m
                     WHERE m.sent_at IS NULL AND m.retry_at <= $1
                       AND (m.recovery OR NOT EXISTS (
                           SELECT 1 FROM pv_alert_outbox sent
                           WHERE sent.rule_key = m.rule_key AND sent.recipient = m.recipient
                             AND NOT sent.recovery AND sent.sent_at > $2
                       ))
                       AND NOT EXISTS (
                           SELECT 1 FROM pv_alert_outbox earlier
                           WHERE earlier.rule_key = m.rule_key AND earlier.recipient = m.recipient
                             AND earlier.sent_at IS NULL AND earlier.id < m.id
                       )
                 ), head AS (
                     SELECT recipient, recovery FROM eligible
                     WHERE recovery OR attempts > 0 OR queued_at <= $3
                     ORDER BY recovery DESC, retry_at, id LIMIT 1
                 ), batch AS (
                     SELECT e.id FROM eligible e JOIN head h
                       ON e.recipient = h.recipient AND e.recovery = h.recovery
                     ORDER BY e.retry_at, e.id LIMIT $4
                 )
                 UPDATE pv_alert_outbox SET retry_at = $5, attempts = attempts + 1
                 WHERE id IN (SELECT id FROM batch) AND sent_at IS NULL AND retry_at <= $1
                 RETURNING id, recipient, subject, body, attempts, queued_at, recovery",
            )
            .bind(now)
            .bind(now - ALERT_INTERVAL)
            .bind(alarm_queued_before)
            .bind(limit)
            .bind(now + 60)
            .fetch_all(pool)
            .await?;
            messages.sort_unstable_by_key(|mail| mail.id);
            Ok(messages)
        })
    }

    pub async fn finish_alert_mail(
        &self,
        mail: &AlertMail,
        now: i64,
        retry_at: Option<i64>,
    ) -> Result<()> {
        self.finish_alert_batch(std::slice::from_ref(mail), now, retry_at)
            .await
    }

    /// Record the common SMTP result for every row in the email atomically.
    pub async fn finish_alert_batch(
        &self,
        messages: &[AlertMail],
        now: i64,
        retry_at: Option<i64>,
    ) -> Result<()> {
        with_pool!(self, |pool| {
            let mut tx = pool.begin().await?;
            for mail in messages {
                if let Some(at) = retry_at {
                    sqlx::query(
                        "UPDATE pv_alert_outbox SET retry_at = $1
                         WHERE id = $2 AND attempts = $3 AND sent_at IS NULL",
                    )
                    .bind(at)
                    .bind(mail.id)
                    .bind(mail.attempts)
                    .execute(&mut *tx)
                    .await?;
                } else {
                    let key: Option<String> = sqlx::query_scalar(
                        "UPDATE pv_alert_outbox SET sent_at = $1
                         WHERE id = $2 AND attempts = $3 AND sent_at IS NULL RETURNING rule_key",
                    )
                    .bind(now)
                    .bind(mail.id)
                    .bind(mail.attempts)
                    .fetch_optional(&mut *tx)
                    .await?;
                    if let Some(key) = key {
                        sqlx::query(
                            "DELETE FROM pv_alert_outbox
                             WHERE rule_key = $1 AND recipient = $2 AND id < $3 AND sent_at IS NOT NULL
                               AND recovery = $4",
                        )
                        .bind(key)
                        .bind(&mail.recipient)
                        .bind(mail.id)
                        .bind(mail.recovery)
                        .execute(&mut *tx)
                        .await?;
                    }
                }
            }
            tx.commit().await?;
            Ok(())
        })
    }
}
