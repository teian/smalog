use std::collections::BTreeMap;
use std::time::Duration;

use chrono::Utc;
use lettre::transport::smtp::client::{Certificate, Tls, TlsParameters};
use lettre::{AsyncSmtpTransport, Tokio1Executor};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio_rustls::rustls::{pki_types::PrivatePkcs8KeyDer, ServerConfig};

use super::*;

const START: i64 = 1_786_104_000; // Aligned UTC hour.
const BASE: &str = r#"
[plant]
name = "Roof"
latitude = 52.52
longitude = 13.41
[database]
url = "sqlite::memory:"
[service]
interval = 300
timezone = "UTC"
[[inverter]]
name = "East"
communication = "ethernet"
address = "192.0.2.1"
password = "test"
"#;

fn test_config(missing: bool, underproduction: bool) -> Config {
    Config::parse(&format!(
        r#"{BASE}
[alerts]
missing_data = {missing}
underproduction = {underproduction}
production_start = "00:00"
production_end = "23:59"
confirm = 2
recover = 2
missing_trackers = [{{ inverter = "East", tracker = 1 }}]
[alerts.smtp]
host = "localhost"
port = 1
sender = "smalog@example.test"
recipients = ["one@example.test", "two@example.test"]
[alerts.forecast]
minimum_wh = 100.0
alarm_ratio = 0.5
recovery_ratio = 0.8
[[alerts.forecast.targets]]
inverter = "East"
ac_limit_w = 5000.0
arrays = [{{ capacity_wp = 6000.0, tilt = 35.0, azimuth = -90.0, efficiency = 0.85 }}]
"#,
    ))
    .unwrap()
}

fn reading(ac: i32, dc: Option<i32>) -> Reading {
    Reading {
        bluetooth: false,
        address: "192.0.2.1".into(),
        serial: 123,
        spot: LiveSpot {
            received: true,
            total_ac_w: Some(ac),
            tracker_w: dc.map(|watts| (1, watts)).into_iter().collect(),
            ..LiveSpot::default()
        },
    }
}

impl Monitor {
    async fn observe_at(&mut self, now: i64, readings: &[Reading]) {
        self.observe(now, now, readings).await;
    }
}

async fn monitor(config: &Config, db: Arc<Db>) -> Monitor {
    let mut monitor = Monitor::start(config, db, Tz::UTC).await.unwrap().unwrap();
    // Use simulated poll times and inject forecasts or a local relay below.
    for worker in monitor.workers.drain(..) {
        worker.abort();
    }
    monitor
}

async fn drain(db: &Db, now: i64) -> Vec<String> {
    let mut mail = Vec::new();
    while let Some(message) = db.claim_alert_mail(now).await.unwrap() {
        mail.push(format!("{}\n{}", message.subject, message.body));
        db.finish_alert_mail(&message, now, None).await.unwrap();
    }
    mail
}

#[test]
fn independent_switches_and_forecast_configuration() {
    for (missing, forecast) in [(false, false), (true, false), (false, true), (true, true)] {
        let config = test_config(missing, forecast);
        assert_eq!(config.alerts.enabled(), missing || forecast);
        assert_eq!(config.alerts.missing_data, missing);
        assert_eq!(config.alerts.underproduction, forecast);
    }
    assert!(Config::parse(BASE).is_ok());
    let missing_only = r#"
[alerts]
missing_data = true
[alerts.smtp]
host = "localhost"
sender = "smalog@example.test"
recipients = ["one@example.test"]
"#;
    assert!(Config::parse(&format!("{BASE}{missing_only}")).is_ok());
    assert!(Config::parse(&format!(
        "{BASE}{}",
        missing_only.replace("missing_data", "underproduction")
    ))
    .is_err());
}

#[tokio::test]
async fn missing_data_startup_skips_stale_snapshots_and_recovers() {
    let config = test_config(true, false);
    let db = Arc::new(Db::connect(&config.database.url, Tz::UTC).await.unwrap());
    let mut monitor = monitor(&config, db.clone()).await;
    monitor.observe_at(START, &[]).await;
    monitor.skip();
    monitor.observe_at(START + 300, &[]).await;
    assert!(drain(&db, START + 300).await.is_empty());

    // Default-filled data and readings from another endpoint cannot recover this device.
    let mut stale = reading(0, None);
    stale.spot = LiveSpot::default();
    let mut other = reading(1000, Some(1000));
    other.address = "192.0.2.2".into();
    monitor.observe_at(START + 600, &[stale, other]).await;
    let mail = drain(&db, START + 600).await;
    assert_eq!(mail.len(), 2);
    assert!(mail
        .iter()
        .all(|message| message.contains("Alert") && message.contains("192.0.2.1")));

    for i in [3, 4] {
        monitor
            .observe_at(START + i * 300, &[reading(0, Some(0))])
            .await;
    }
    let mail = drain(&db, START + 1200).await;
    assert_eq!(mail.len(), 2);
    assert!(mail.iter().all(|message| message.contains("Recovery")));

    for i in [5, 6] {
        monitor
            .observe_at(START + i * 300, &[reading(0, None)])
            .await;
    }
    let mail = drain(&db, START + 1800).await;
    assert_eq!(mail.len(), 2);
    assert!(mail.iter().all(|message| message.contains("DC tracker 1")));
}

#[tokio::test]
async fn hourly_underproduction_requires_coverage_and_forecast_and_recovers() {
    let config = test_config(false, true);
    let db = Arc::new(Db::connect(&config.database.url, Tz::UTC).await.unwrap());
    let mut monitor = monitor(&config, db.clone()).await;
    let start = START.div_euclid(HOUR) * HOUR;
    monitor
        .predictions
        .write()
        .await
        .extend(BTreeMap::from_iter((0..=7).filter(|hour| *hour != 1).map(
            |hour| {
                (
                    start + hour * HOUR,
                    vec![Some(Expectation {
                        issued: start - HOUR,
                        wh: if hour == 0 { 20.0 } else { 1000.0 },
                    })],
                )
            },
        )));

    // Hour 0 is below the minimum, hour 1 lacks a forecast, hour 2
    // has a gap. Hours 3 and 4 have valid 0 W samples throughout.
    for step in 0..=60 {
        let now = start + step * 300;
        if (26..=30).contains(&step) {
            monitor.observe_at(now, &[]).await;
        } else {
            monitor.observe_at(now, &[reading(0, None)]).await;
        }
        if step < 60 {
            assert!(drain(&db, now).await.is_empty());
        }
    }
    let mail = drain(&db, start + 5 * HOUR).await;
    assert_eq!(mail.len(), 2);
    assert!(mail
        .iter()
        .all(|message| message.contains("PV underproduction")
            && message.contains("Forecast yield: 1000 Wh")));

    // Hour 5 recovers, hour 6 has no usable forecast, so the open incident
    // survives until hours 7 and 8 both confirm good production.
    monitor
        .predictions
        .write()
        .await
        .remove(&(start + 6 * HOUR));
    monitor.predictions.write().await.insert(
        start + 8 * HOUR,
        vec![Some(Expectation {
            issued: start + 4 * HOUR,
            wh: 1000.0,
        })],
    );
    for step in 61..=108 {
        let now = start + step * 300;
        monitor.observe_at(now, &[reading(1000, None)]).await;
        if step < 108 {
            assert!(drain(&db, now).await.is_empty());
        }
    }
    assert_eq!(drain(&db, start + 9 * HOUR).await.len(), 2);
}

#[tokio::test]
async fn persists_incident_and_outbox_tls_sqlite() {
    let dir = tempfile::tempdir().unwrap();
    exercise(&format!(
        "sqlite://{}",
        dir.path().join("alerts.db").display()
    ))
    .await;
}

#[tokio::test]
async fn persists_incident_and_outbox_tls_postgres() {
    let Ok(url) = std::env::var("SMALOG_TEST_POSTGRES_URL") else {
        return;
    };
    let admin = sqlx::PgPool::connect(&url).await.unwrap();
    let schema = format!("pv_alert_test_{}", std::process::id());
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!("CREATE SCHEMA {schema}")))
        .execute(&admin)
        .await
        .unwrap();
    let mut isolated = reqwest::Url::parse(&url).unwrap();
    isolated
        .query_pairs_mut()
        .append_pair("options", &format!("-c search_path={schema}"));
    exercise(isolated.as_str()).await;
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!("DROP SCHEMA {schema} CASCADE")))
        .execute(&admin)
        .await
        .unwrap();
}

async fn exercise(url: &str) {
    let config = test_config(true, false);
    let db = Arc::new(Db::connect(url, Tz::UTC).await.unwrap());
    let now = Utc::now().timestamp();
    let mut first = monitor(&config, db.clone()).await;
    first.observe_at(START, &[]).await;
    first.observe_at(START + 300, &[]).await;
    drop(first);
    drop(db);
    let db = Arc::new(Db::connect(url, Tz::UTC).await.unwrap());
    let mut running = monitor(&config, db.clone()).await;
    running.observe_at(START + 600, &[]).await;
    running.observe_at(START + 900, &[]).await;
    running
        .observe_at(START + 1200, &[reading(0, Some(0))])
        .await;
    running
        .observe_at(START + 1500, &[reading(0, Some(0))])
        .await;

    let (relay, mut accepted, server) = relay().await;
    let smtp = config.alerts.smtp.clone().unwrap();
    let worker = tokio::spawn(super::mail::deliver(
        db.clone(),
        smtp.clone(),
        relay.clone(),
    ));
    let recv = |mut rx: tokio::sync::mpsc::UnboundedReceiver<String>| async move {
        let message = tokio::time::timeout(Duration::from_secs(8), rx.recv())
            .await
            .unwrap()
            .unwrap();
        (message, rx)
    };
    let (alarm, rx) = recv(accepted).await;
    let (recovery, rx) = recv(rx).await;
    accepted = rx;
    assert!(alarm.contains("two@example.test") && alarm.contains("Alert"));
    assert!(recovery.contains("two@example.test") && recovery.contains("Recovery"));
    wait_for_delivered(&db, 2).await;

    worker.abort();
    let failed = db.claim_alert_mail(now + 600).await.unwrap().unwrap();
    assert_eq!(failed.recipient, "one@example.test");
    assert_eq!(failed.attempts, 2);
    db.finish_alert_mail(&failed, now, Some(now)).await.unwrap();
    let worker = tokio::spawn(super::mail::deliver(db.clone(), smtp, relay));
    let (alarm, rx) = recv(accepted).await;
    let (recovery, mut rx) = recv(rx).await;
    assert!(alarm.contains("one@example.test") && alarm.contains("Alert"));
    assert!(recovery.contains("one@example.test") && recovery.contains("Recovery"));
    assert!(tokio::time::timeout(Duration::from_millis(150), rx.recv())
        .await
        .is_err());
    worker.abort();
    server.abort();

    running.observe_at(START + 1800, &[]).await;
    running.observe_at(START + 2100, &[]).await;
    let mut disabled = config;
    disabled.alerts.missing_data = false;
    assert!(Monitor::start(&disabled, db.clone(), Tz::UTC)
        .await
        .unwrap()
        .is_none());
    assert!(drain(&db, now + 600).await.is_empty());
    grouped_delivery(db, disabled.alerts.smtp.unwrap()).await;
}

async fn wait_for_delivered(db: &Db, count: i64) {
    tokio::time::timeout(Duration::from_secs(8), async {
        const QUERY: &str = "SELECT COUNT(*) FROM pv_alert_outbox WHERE sent_at IS NOT NULL";
        loop {
            let delivered: i64 = match db {
                Db::Sqlite { pool, .. } => sqlx::query_scalar(QUERY).fetch_one(pool).await.unwrap(),
                Db::Postgres { pool, .. } => {
                    sqlx::query_scalar(QUERY).fetch_one(pool).await.unwrap()
                }
            };
            if delivered == count {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}

async fn grouped_delivery(db: Arc<Db>, mut smtp: config::SmtpConfig) {
    smtp.recipients = vec!["two@example.test".into(), "three@example.test".into()];
    let keys = ["roof-east".to_owned(), "roof-west".to_owned()];
    db.reconcile_alerts(&HashSet::from(keys.clone()))
        .await
        .unwrap();
    let now = Utc::now().timestamp();
    for (offset, key) in keys.iter().enumerate() {
        db.transition_alert(
            key,
            true,
            &smtp.recipients,
            "Alert",
            key,
            now + offset as i64,
        )
        .await
        .unwrap();
    }
    assert!(db
        .claim_alert_batch(now, now - 2, 50)
        .await
        .unwrap()
        .is_empty());

    let (tls, mut received, server) = relay().await;
    let mut worker = tokio::spawn(super::mail::deliver(db.clone(), smtp.clone(), tls.clone()));
    for event in ["Alerts", "Recoveries"] {
        if event == "Recoveries" {
            wait_for_delivered(&db, 4).await;
            worker.abort();
            for key in &keys {
                db.transition_alert(
                    key,
                    false,
                    &smtp.recipients,
                    "Recovery",
                    key,
                    Utc::now().timestamp(),
                )
                .await
                .unwrap();
            }
            worker = tokio::spawn(super::mail::deliver(db.clone(), smtp.clone(), tls.clone()));
        }
        let mut recipients = HashSet::new();
        for _ in 0..2 {
            let message = tokio::time::timeout(Duration::from_secs(8), received.recv())
                .await
                .unwrap()
                .unwrap();
            assert!(
                message.contains(event)
                    && message.contains("roof-east")
                    && message.contains("roof-west")
            );
            let two = message.contains("two@example.test");
            let three = message.contains("three@example.test");
            assert_ne!(two, three);
            recipients.insert(two);
        }
        assert_eq!(recipients.len(), 2);
    }
    assert!(
        tokio::time::timeout(Duration::from_millis(150), received.recv())
            .await
            .is_err()
    );
    worker.abort();
    server.abort();
}

async fn relay() -> (
    AsyncSmtpTransport<Tokio1Executor>,
    tokio::sync::mpsc::UnboundedReceiver<String>,
    JoinHandle<()>,
) {
    let cert = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
    let key = PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der()).into();
    // The test only needs TLS 1.2/1.3 and deliberately uses the same
    // ring-only backend as the SMTP client.
    #[allow(deprecated)]
    let tls = ServerConfig::builder_with_provider(Arc::new(
        tokio_rustls::rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(vec![cert.cert.der().clone()], key)
    .unwrap();
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(tls));
    let certificate = Certificate::from_der(cert.cert.der().to_vec()).unwrap();
    let tls = TlsParameters::builder("localhost".into())
        .add_root_certificate(certificate)
        .build()
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let transport = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous("localhost")
        .tls(Tls::Wrapper(tls))
        .port(listener.local_addr().unwrap().port())
        .build();
    let (sent, received) = tokio::sync::mpsc::unbounded_channel();
    let server = tokio::spawn(async move {
        let mut rejected = false;
        while let Ok((socket, _)) = listener.accept().await {
            let Ok(socket) = acceptor.accept(socket).await else {
                continue;
            };
            let mut socket = BufReader::new(socket);
            socket
                .get_mut()
                .write_all(b"220 localhost test relay\r\n")
                .await
                .unwrap();
            let mut plain = String::new();
            while socket.read_line(&mut plain).await.unwrap_or_default() > 0 {
                let command = plain.trim_end();
                let response = if command.starts_with("RCPT TO:")
                    && command.contains("one@example.test")
                    && !rejected
                {
                    rejected = true;
                    "450 temporary failure\r\n"
                } else if command == "DATA" {
                    socket
                        .get_mut()
                        .write_all(b"354 end with dot\r\n")
                        .await
                        .unwrap();
                    let mut data = String::new();
                    loop {
                        let mut line = String::new();
                        if socket.read_line(&mut line).await.unwrap_or_default() == 0
                            || line == ".\r\n"
                        {
                            break;
                        }
                        data.push_str(&line);
                    }
                    sent.send(data).unwrap();
                    "250 accepted\r\n"
                } else if command == "QUIT" {
                    socket.get_mut().write_all(b"221 bye\r\n").await.unwrap();
                    break;
                } else {
                    "250 localhost\r\n"
                };
                if socket
                    .get_mut()
                    .write_all(response.as_bytes())
                    .await
                    .is_err()
                {
                    break;
                }
                plain.clear();
            }
        }
    });
    (transport, received, server)
}

#[tokio::test]
async fn recurring_fault_is_limited_across_restart_and_new_status_replaces_pending_mail() {
    let dir = tempfile::tempdir().unwrap();
    let url = format!("sqlite://{}", dir.path().join("rate.db").display());
    let config = test_config(true, false);
    let db = Arc::new(Db::connect(&url, Tz::UTC).await.unwrap());
    let mut first = monitor(&config, db.clone()).await;
    first.observe_at(START, &[]).await;
    first.observe_at(START + 300, &[]).await;
    assert_eq!(drain(&db, START + 300).await.len(), 2);
    drop(first);
    drop(db);

    let db = Arc::new(Db::connect(&url, Tz::UTC).await.unwrap());
    let mut resumed = monitor(&config, db.clone()).await;
    resumed
        .observe_at(START + 600, &[reading(0, Some(0))])
        .await;
    resumed
        .observe_at(START + 900, &[reading(0, Some(0))])
        .await;
    resumed.observe_at(START + 1200, &[]).await;
    resumed.observe_at(START + 1500, &[]).await;
    assert!(drain(&db, START + 300 + 86_399).await.is_empty());
    let mail = drain(&db, START + 300 + 86_400).await;
    assert_eq!(mail.len(), 2);
    assert!(mail.iter().all(|message| message.contains("Alert")));
    assert!(drain(&db, START + 300 + 2 * 86_400).await.is_empty());
}
