use std::collections::BTreeMap;

use crate::config::{Config, InverterCommunication, InverterConfig};
use crate::storage::{local_day_utc_bounds, ArchiveImport, Db};
use crate::{Error, Result};
use chrono::{Datelike, Days, NaiveDate, Utc};
use chrono_tz::Tz;
use serde::Serialize;
use smalog_connection::{
    BluetoothConnection, Collector, Connection, PollOptions, SpeedwireConnection,
    SpeedwireInverterSpec,
};

const DAY_ARCHIVE_DAYS: u64 = 63;

pub struct Plan {
    scope: Scope,
    selected: Vec<InverterConfig>,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ArchiveKind {
    Connection,
    FiveMinute,
    DailyYield,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveWindow {
    pub inverter: String,
    pub serial: Option<u32>,
    pub kind: ArchiveKind,
    pub period: String,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    Complete,
    AlreadyComplete,
    Empty,
    OutsideHorizon,
    Failed,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowReport {
    pub window: ArchiveWindow,
    pub outcome: Outcome,
    pub inserted: usize,
    pub matched: usize,
    pub conflicts: usize,
    pub missing: Option<usize>,
    pub error: Option<String>,
}

impl ArchiveWindow {
    fn report(
        &self,
        outcome: Outcome,
        missing: Option<usize>,
        stats: ArchiveImport,
    ) -> WindowReport {
        WindowReport {
            window: self.clone(),
            outcome,
            inserted: stats.inserted,
            matched: stats.matched,
            conflicts: stats.conflicts,
            missing,
            error: None,
        }
    }

    fn failure(&self, missing: Option<usize>, error: impl std::fmt::Display) -> WindowReport {
        let mut report = self.report(Outcome::Failed, missing, ArchiveImport::default());
        report.error = Some(error.to_string());
        report
    }
}

pub enum Progress {
    Started(ArchiveWindow),
    Finished(WindowReport),
}

impl Plan {
    pub fn new(
        config: &Config,
        from: NaiveDate,
        to: NaiveDate,
        inverter: Option<&str>,
        apply: bool,
    ) -> Result<Self> {
        let timezone = config.timezone()?;
        let today = Utc::now().with_timezone(&timezone).date_naive();
        let scope = Scope::new(from, to, today, timezone, apply)?;
        let selected = select(&config.inverters, inverter)?;
        for entry in &selected {
            if !entry.is_ethernet() {
                entry.to_bluetooth_params(timezone)?;
            }
        }
        Ok(Self {
            scope,
            selected: selected.into_iter().cloned().collect(),
        })
    }

    pub async fn run(&self, db: &Db, mut progress: impl FnMut(Progress) + Send) -> bool {
        let mut success = true;
        for entry in &self.selected {
            let window = ArchiveWindow {
                inverter: entry.name.clone(),
                serial: None,
                kind: ArchiveKind::Connection,
                period: String::new(),
            };
            let mut active = window.clone();
            progress(Progress::Started(window));
            let result = backfill(db, &self.scope, entry, &mut |event| {
                if let Progress::Started(window) = &event {
                    active = window.clone();
                }
                progress(event);
            })
            .await;
            match result {
                Ok(complete) => success &= complete,
                Err(error) => {
                    progress(Progress::Finished(active.failure(None, error)));
                    success = false;
                }
            }
        }
        success
    }
}

fn select<'a>(
    configured: &'a [InverterConfig],
    inverter: Option<&str>,
) -> Result<Vec<&'a InverterConfig>> {
    let selected: Vec<_> = configured
        .iter()
        .filter(|entry| inverter.is_none_or(|name| entry.name == name))
        .collect();
    if selected.is_empty() || (inverter.is_some() && selected.len() != 1) {
        return Err(Error::Config(
            "select a unique configured inverter name or use --all".into(),
        ));
    }
    Ok(selected)
}

struct Scope {
    from: NaiveDate,
    end: NaiveDate,
    recent: NaiveDate,
    timezone: Tz,
    apply: bool,
}

impl Scope {
    fn new(
        from: NaiveDate,
        to: NaiveDate,
        today: NaiveDate,
        timezone: Tz,
        apply: bool,
    ) -> Result<Self> {
        if from > to || to >= today {
            return Err(Error::Config(
                "archive range must be ordered and contain completed local dates".into(),
            ));
        }
        let (start, _) = local_day_utc_bounds(timezone, from)?;
        let (_, end) = local_day_utc_bounds(timezone, to)?;
        // Month requests include a buffer before and after the month and use
        // unsigned 32-bit Unix timestamps on the wire.
        if start < 35 * 86_400 || end > i64::from(u32::MAX) - 35 * 86_400 {
            return Err(Error::Config(
                "archive dates exceed the inverter protocol timestamp range".into(),
            ));
        }
        Ok(Self {
            from,
            end: to.succ_opt().expect("validated protocol range"),
            recent: today
                .checked_sub_days(Days::new(DAY_ARCHIVE_DAYS))
                .expect("current date"),
            timezone,
            apply,
        })
    }
}

async fn backfill(
    db: &Db,
    scope: &Scope,
    entry: &InverterConfig,
    progress: &mut (impl FnMut(Progress) + Send),
) -> Result<bool> {
    let connector: Box<dyn Connection> = match &entry.communication {
        InverterCommunication::Ethernet { address, serial } => Box::new(
            SpeedwireConnection::connect(vec![SpeedwireInverterSpec {
                address: address.clone(),
                serial: *serial,
                password: entry.password.clone(),
                user_group: entry.user_group,
            }])
            .await?,
        ),
        InverterCommunication::Bluetooth { .. } => {
            let mut params = entry.to_bluetooth_params(scope.timezone)?;
            params.capture = None;
            let connector: BluetoothConnection =
                BluetoothConnection::new(params).only_configured_peer();
            Box::new(connector)
        }
    };
    let mut collector = Collector::new(connector, scope.timezone, PollOptions::default());
    let devices = collector.begin_archive().await?;
    let result = if let [device] = devices.as_slice() {
        backfill_inverter(
            db,
            scope,
            &mut collector,
            device.serial,
            &entry.name,
            progress,
        )
        .await
    } else {
        Err(Error::Protocol(format!(
            "expected one device, discovered {}",
            devices.len()
        )))
    };
    collector.end_archive().await;
    result
}

async fn backfill_inverter(
    db: &Db,
    scope: &Scope,
    collector: &mut Collector,
    serial: u32,
    inverter: &str,
    progress: &mut (impl FnMut(Progress) + Send),
) -> Result<bool> {
    let for_window = |kind, period| ArchiveWindow {
        inverter: inverter.to_owned(),
        serial: Some(serial),
        kind,
        period,
    };
    let mut success = true;
    if scope.from < scope.recent {
        let through = scope
            .end
            .min(scope.recent)
            .pred_opt()
            .expect("validated archive range");
        let window = for_window(
            ArchiveKind::FiveMinute,
            format!("{} – {through}", scope.from),
        );
        progress(Progress::Finished(window.report(
            Outcome::OutsideHorizon,
            None,
            ArchiveImport::default(),
        )));
    }
    for date in scope
        .from
        .max(scope.recent)
        .iter_days()
        .take_while(|date| *date < scope.end)
    {
        let window = for_window(ArchiveKind::FiveMinute, date.to_string());
        progress(Progress::Started(window.clone()));
        let (start, end) = local_day_utc_bounds(scope.timezone, date)?;
        let mut coverage = db.archive_energy_coverage(serial, start, end).await?;
        let missing = missing_slots(start, end, &coverage);
        if missing == 0 {
            progress(Progress::Finished(window.report(
                Outcome::AlreadyComplete,
                Some(0),
                ArchiveImport::default(),
            )));
            continue;
        }

        let samples = match collector.read_archive_day(serial, start, end).await {
            Ok(samples) => samples,
            Err(error) => {
                progress(Progress::Finished(window.failure(Some(missing), error)));
                success = false;
                continue;
            }
        };
        let report = if scope.apply {
            let result = db.import_archive_energy(serial, &samples).await?;
            coverage = db.archive_energy_coverage(serial, start, end).await?;
            result
        } else {
            preview(
                &mut coverage,
                samples.iter().map(|sample| {
                    (
                        sample.measured_at.get(),
                        sample.total_energy.get(),
                        i64::from(sample.power.get()),
                    )
                }),
                true,
            )
        };
        let outcome = if samples.is_empty() {
            Outcome::Empty
        } else {
            Outcome::Complete
        };
        progress(Progress::Finished(window.report(
            outcome,
            Some(missing_slots(start, end, &coverage)),
            report,
        )));
    }

    let mut start = scope.from;
    while start < scope.end {
        let first = start.with_day(1).expect("first of month");
        let end = first
            .checked_add_months(chrono::Months::new(1))
            .expect("validated protocol range")
            .min(scope.end);
        let window = for_window(ArchiveKind::DailyYield, start.format("%Y-%m").to_string());
        progress(Progress::Started(window.clone()));
        let mut coverage = db.archive_yield_coverage(serial, start, end).await?;
        let missing = missing_days(start, end, &coverage);
        if missing == 0 {
            progress(Progress::Finished(window.report(
                Outcome::AlreadyComplete,
                Some(0),
                ArchiveImport::default(),
            )));
            start = end;
            continue;
        }

        let samples = match collector
            .read_archive_month(serial, start.year(), start.month())
            .await
        {
            Ok(samples) => samples,
            Err(error) => {
                progress(Progress::Finished(window.failure(Some(missing), error)));
                success = false;
                start = end;
                continue;
            }
        };
        let samples: Vec<_> = samples
            .into_iter()
            .filter_map(|sample| {
                let date = chrono::DateTime::from_timestamp(sample.measured_at.get(), 0)?
                    .with_timezone(&scope.timezone)
                    .date_naive();
                (start <= date && date < end).then_some((date, sample))
            })
            .collect();
        let report = if scope.apply {
            let result = db.import_archive_yield(serial, &samples).await?;
            coverage = db.archive_yield_coverage(serial, start, end).await?;
            result
        } else {
            preview(
                &mut coverage,
                samples.iter().map(|(date, sample)| {
                    (
                        date.to_string(),
                        sample.total_energy.get(),
                        sample.daily_energy.get(),
                    )
                }),
                false,
            )
        };
        let outcome = if samples.is_empty() {
            Outcome::Empty
        } else {
            Outcome::Complete
        };
        progress(Progress::Finished(window.report(
            outcome,
            Some(missing_days(start, end, &coverage)),
            report,
        )));
        start = end;
    }
    Ok(success)
}

fn missing_slots(
    start: i64,
    end: i64,
    stored: &BTreeMap<i64, (Option<i64>, Option<i64>)>,
) -> usize {
    let aligned = start + (300 - start.rem_euclid(300)).rem_euclid(300);
    (aligned..end)
        .step_by(300)
        .filter(|time| !matches!(stored.get(time), Some((Some(_), Some(_)))))
        .count()
}

fn missing_days(
    start: NaiveDate,
    end: NaiveDate,
    stored: &BTreeMap<String, (Option<i64>, Option<i64>)>,
) -> usize {
    start
        .iter_days()
        .take_while(|date| *date < end)
        .filter(|date| !matches!(stored.get(&date.to_string()), Some((_, Some(_)))))
        .count()
}

fn preview<K: Ord>(
    coverage: &mut BTreeMap<K, (Option<i64>, Option<i64>)>,
    candidates: impl IntoIterator<Item = (K, i64, i64)>,
    fill_total: bool,
) -> ArchiveImport {
    let mut report = ArchiveImport::default();
    for (key, energy, value) in candidates {
        let stored = coverage.entry(key).or_default();
        if *stored == (Some(energy), Some(value)) {
            report.matched += 1;
        } else if (stored.1.is_none() || (fill_total && stored.0.is_none()))
            && stored.0.is_none_or(|total| total == energy)
            && stored.1.is_none_or(|existing| existing == value)
        {
            *stored = (Some(energy), Some(value));
            report.inserted += 1;
        } else {
            report.conflicts += 1;
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_keeps_zeros_and_reports_partial_conflicts() {
        let mut coverage = BTreeMap::from([
            (0, (Some(40), Some(0))),
            (300, (Some(40), None)),
            (600, (Some(80), None)),
        ]);
        let report = preview(
            &mut coverage,
            [(0, 40, 0), (300, 40, 0), (600, 70, 360)],
            true,
        );
        assert_eq!(
            report,
            ArchiveImport {
                inserted: 1,
                matched: 1,
                conflicts: 1
            }
        );
        assert_eq!(coverage[&0], (Some(40), Some(0)));
        assert_eq!(coverage[&600], (Some(80), None));
        assert_eq!(missing_slots(0, 900, &coverage), 1);
    }
}
