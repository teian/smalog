use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::Utc;
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::archive_backfill::{ArchiveWindow, Plan, Progress, WindowReport};
use crate::config::Config;
use crate::storage::Db;

use super::ApiState;

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    from: String,
    to: String,
    inverter: Option<String>,
    #[serde(default)]
    apply: bool,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
enum JobState {
    Queued,
    Running,
    Complete,
    Failed,
}

impl JobState {
    fn active(self) -> bool {
        matches!(self, Self::Queued | Self::Running)
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Job {
    request: Request,
    state: JobState,
    started_at: Option<i64>,
    finished_at: Option<i64>,
    current: Option<ArchiveWindow>,
    reports: Vec<WindowReport>,
    error: Option<String>,
}

pub(super) struct ArchiveJobs {
    config: Config,
    db: Arc<Db>,
    timezone: Tz,
    transport: Arc<tokio::sync::Mutex<()>>,
    latest: Mutex<Option<Job>>,
}

impl ArchiveJobs {
    pub(super) fn new(
        config: Config,
        db: Arc<Db>,
        timezone: Tz,
        transport: Arc<tokio::sync::Mutex<()>>,
    ) -> Self {
        Self {
            config,
            db,
            timezone,
            transport,
            latest: Mutex::new(None),
        }
    }

    fn snapshot(&self) -> Option<Job> {
        self.latest.lock().expect("archive job mutex").clone()
    }

    fn update(&self, update: impl FnOnce(&mut Job)) {
        if let Some(job) = self.latest.lock().expect("archive job mutex").as_mut() {
            update(job);
        }
    }

    fn enqueue(&self, request: Request) -> Option<Job> {
        let mut latest = self.latest.lock().expect("archive job mutex");
        if latest.as_ref().is_some_and(|job| job.state.active()) {
            return None;
        }
        let job = Job {
            request,
            state: JobState::Queued,
            started_at: None,
            finished_at: None,
            current: None,
            reports: Vec::new(),
            error: None,
        };
        *latest = Some(job.clone());
        Some(job)
    }

    fn spawn(self: &Arc<Self>, plan: Plan) {
        let jobs = Arc::clone(self);
        let runner = Arc::clone(self);
        let task = tokio::spawn(async move {
            let _transport = runner.transport.lock().await;
            runner.update(|job| {
                job.state = JobState::Running;
                job.started_at = Some(Utc::now().timestamp());
            });
            plan.run(&runner.db, |progress| {
                runner.update(|job| match progress {
                    Progress::Started(window) => job.current = Some(window),
                    Progress::Finished(report) => {
                        job.current = None;
                        job.reports.push(report);
                    }
                });
            })
            .await
        });
        tokio::spawn(async move {
            let result = task.await;
            jobs.update(|job| {
                job.state = if matches!(result, Ok(true)) {
                    JobState::Complete
                } else {
                    JobState::Failed
                };
                if let Err(error) = result {
                    tracing::error!(%error, "archive job stopped unexpectedly");
                    job.error = Some("Archive job stopped unexpectedly".into());
                }
                job.finished_at = Some(Utc::now().timestamp());
                job.current = None;
            });
        });
    }
}

pub(super) async fn status(State(state): State<ApiState>) -> Response {
    let Some(jobs) = state.archive_jobs else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let today = Utc::now().with_timezone(&jobs.timezone).date_naive();
    Json(json!({
        "latestCompletedDate": today.pred_opt().map(|date| date.to_string()),
        "timezone": jobs.timezone.name(),
        "inverters": jobs.config.inverters.iter().map(|inverter| &inverter.name).collect::<Vec<_>>(),
        "job": jobs.snapshot(),
    }))
    .into_response()
}

pub(super) async fn start(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Json(request): Json<Request>,
) -> Response {
    // The marker makes a browser preflight cross-origin requests. This route
    // deliberately has no CORS layer, unlike the read-only dashboard APIs.
    if headers
        .get("x-smalog-archive")
        .and_then(|value| value.to_str().ok())
        != Some("start")
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(jobs) = state.archive_jobs else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(from) = super::parse_history_date(Some(&request.from))
        .ok()
        .flatten()
    else {
        return super::bad_parameter("from", "date must use YYYY-MM-DD format");
    };
    let Some(to) = super::parse_history_date(Some(&request.to)).ok().flatten() else {
        return super::bad_parameter("to", "date must use YYYY-MM-DD format");
    };
    let plan = match Plan::new(
        &jobs.config,
        from,
        to,
        request.inverter.as_deref(),
        request.apply,
    ) {
        Ok(plan) => plan,
        Err(error) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": error.to_string() })),
            )
                .into_response();
        }
    };
    let Some(job) = jobs.enqueue(request) else {
        return (
            StatusCode::CONFLICT,
            Json(json!({ "error": "An archive job is already active" })),
        )
            .into_response();
    };
    jobs.spawn(plan);
    (StatusCode::ACCEPTED, Json(job)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive_backfill::{ArchiveKind, Outcome};
    use axum::http::header::{ACCESS_CONTROL_ALLOW_ORIGIN, ORIGIN};
    use serde_json::Value;

    #[tokio::test]
    async fn archive_http_rejects_cross_origin_and_overlapping_starts_and_retains_reports() {
        let directory = tempfile::tempdir().unwrap();
        let config_path = directory.path().join("config.toml");
        let db_url = format!("sqlite://{}", directory.path().join("archive.db").display());
        std::fs::write(
            &config_path,
            format!(
                r#"
[plant]
latitude = 0.0
longitude = 0.0

[database]
url = "{db_url}"

[[inverter]]
name = "Roof"
communication = "ethernet"
address = "127.0.0.1"
password = "test"
"#
            ),
        )
        .unwrap();
        let config = Config::load(&config_path).unwrap();
        let tz = config.timezone().unwrap();
        let db = Arc::new(Db::connect(&db_url, tz).await.unwrap());
        let transport = Arc::new(tokio::sync::Mutex::new(()));
        let transport_in_use = transport.lock().await;
        let jobs = Arc::new(ArchiveJobs::new(config, db.clone(), tz, transport.clone()));
        let mut state = ApiState::for_tests(db, tz);
        state.archive_jobs = Some(jobs.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            axum::serve(listener, super::super::http_router(state))
                .await
                .unwrap();
        });
        let path = format!("{base}/api/archive-backfill");
        let client = reqwest::Client::new();

        let preflight = client
            .request(reqwest::Method::OPTIONS, &path)
            .header(ORIGIN, "http://example.test")
            .header("access-control-request-method", "POST")
            .header(
                "access-control-request-headers",
                "content-type,x-smalog-archive",
            )
            .send()
            .await
            .unwrap();
        assert!(!preflight
            .headers()
            .contains_key(ACCESS_CONTROL_ALLOW_ORIGIN));

        let post = |from: &str, to: &str| {
            client
                .post(&path)
                .json(&json!({"from": from, "to": to, "inverter": "Roof"}))
        };
        assert_eq!(
            post("2025-12-01", "2025-12-02")
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            post("2025-12-03", "2025-12-02")
                .header("x-smalog-archive", "start")
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::BAD_REQUEST
        );
        let accepted = post("2025-12-01", "2025-12-02")
            .header("x-smalog-archive", "start")
            .send()
            .await
            .unwrap();
        assert_eq!(accepted.status(), StatusCode::ACCEPTED);
        assert_eq!(accepted.json::<Value>().await.unwrap()["state"], "queued");
        assert_eq!(
            post("2025-12-01", "2025-12-02")
                .header("x-smalog-archive", "start")
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::CONFLICT
        );
        let snapshot = client
            .get(&path)
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap();
        assert_eq!(snapshot["job"]["state"], "queued");
        assert_eq!(snapshot["job"]["request"]["apply"], false);

        jobs.update(|job| {
            job.state = JobState::Complete;
            job.reports.push(WindowReport {
                window: ArchiveWindow {
                    inverter: "Roof".into(),
                    serial: Some(42),
                    kind: ArchiveKind::DailyYield,
                    period: "2025-12".into(),
                },
                outcome: Outcome::Complete,
                inserted: 2,
                matched: 0,
                conflicts: 0,
                missing: Some(0),
                error: None,
            });
        });
        let reloaded = reqwest::get(&path)
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap();
        assert_eq!(reloaded["job"]["state"], "complete");
        assert_eq!(reloaded["job"]["reports"][0]["inserted"], 2);
        server.abort();
        drop(transport_in_use);
    }
}
