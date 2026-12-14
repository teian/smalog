use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use lettre::message::Mailbox;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use smalog_storage::storage::{AlertMail, Db};

use super::config::SmtpConfig;

const BATCH_SIZE: i64 = 50;
const ALARM_GROUP_WAIT_SECONDS: i64 = 2;

pub(super) async fn deliver(
    db: Arc<Db>,
    config: SmtpConfig,
    relay: AsyncSmtpTransport<Tokio1Executor>,
) {
    let Ok(sender) = config.sender.parse::<Mailbox>() else {
        return;
    };
    loop {
        let now = Utc::now().timestamp();
        let messages = match db
            .claim_alert_batch(now, now - ALARM_GROUP_WAIT_SECONDS, BATCH_SIZE)
            .await
        {
            Ok(messages) if !messages.is_empty() => messages,
            Ok(_) => {
                tokio::time::sleep(Duration::from_secs(2)).await;
                continue;
            }
            Err(error) => {
                tracing::warn!(%error, "could not read PV alert mail queue");
                tokio::time::sleep(Duration::from_secs(15)).await;
                continue;
            }
        };
        let first = &messages[0];
        let message = build_message(&sender, first, &messages);
        let accepted = if let Some(message) = message {
            tokio::time::timeout(Duration::from_secs(20), relay.send(message))
                .await
                .is_ok_and(|result| result.is_ok())
        } else {
            false
        };
        let now = Utc::now().timestamp();
        let retry_at = (!accepted).then(|| {
            let attempts = messages
                .iter()
                .map(|message| message.attempts)
                .max()
                .unwrap_or(1);
            tracing::warn!(
                first_mail_id = first.id,
                count = messages.len(),
                attempts,
                "PV alert email delivery failed"
            );
            now + 30 * (1_i64 << attempts.saturating_sub(1).min(7))
        });
        if let Err(error) = db.finish_alert_batch(&messages, now, retry_at).await {
            tracing::warn!(%error, "could not record PV alert delivery result");
        }
    }
}

fn build_message(sender: &Mailbox, first: &AlertMail, messages: &[AlertMail]) -> Option<Message> {
    let recipient = first.recipient.parse::<Mailbox>().ok()?;
    let (subject, body, identifier) = if messages.len() == 1 {
        (
            first.subject.clone(),
            first.body.clone(),
            format!("{}.{}", first.queued_at, first.id),
        )
    } else {
        let event = if first.recovery {
            "Recoveries"
        } else {
            "Alerts"
        };
        let subject = format!("[smalog] {event} - {} PV events", messages.len());
        let mut hasher = DefaultHasher::new();
        let body = messages
            .iter()
            .map(|mail| {
                mail.id.hash(&mut hasher);
                mail.body.trim_end()
            })
            .collect::<Vec<_>>()
            .join("\n\n---\n\n");
        (
            subject,
            body,
            format!("{}.{}.{:x}", first.queued_at, first.id, hasher.finish()),
        )
    };
    Message::builder()
        .from(sender.clone())
        .to(recipient)
        .subject(subject)
        .message_id(Some(format!(
            "<smalog-pv-{identifier}@{}>",
            sender.email.domain()
        )))
        .body(body)
        .ok()
}
