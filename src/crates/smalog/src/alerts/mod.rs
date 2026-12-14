pub mod config;
mod forecast;
mod mail;

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use chrono::{DateTime, NaiveDate, NaiveTime, Timelike};
use chrono_tz::Tz;
use smalog_connection::smadata2::inverter::LiveSpot;
use smalog_storage::storage::Db;
use tokio::task::JoinHandle;

use self::forecast::{Expectation, Predictions, HOUR};
use crate::config::{Config, InverterCommunication};
use crate::{daylight, Result};

pub(crate) struct Reading {
    pub bluetooth: bool,
    pub address: String,
    pub serial: u32,
    pub spot: LiveSpot,
}

pub(crate) struct Monitor {
    db: Arc<Db>,
    rules: Vec<Rule>,
    settings: config::AlertsConfig,
    plant: crate::config::PlantConfig,
    window: Option<(NaiveTime, NaiveTime)>,
    tz: Tz,
    interval: i64,
    last_day: Option<NaiveDate>,
    predictions: Predictions,
    workers: Vec<JoinHandle<()>>,
}

struct Rule {
    key: String,
    target: String,
    device: Device,
    kind: Kind,
    state: Confirmation,
    energy: Energy,
}

#[derive(Clone, Copy)]
enum Kind {
    Device,
    Tracker(u8),
    Yield { index: usize, tracker: Option<u8> },
}

enum Device {
    Ethernet {
        address: Option<String>,
        serial: Option<u32>,
    },
    Bluetooth(String),
}

impl Device {
    fn new(communication: &InverterCommunication) -> Self {
        match communication {
            InverterCommunication::Ethernet { address, serial } => Self::Ethernet {
                address: address.clone(),
                serial: *serial,
            },
            InverterCommunication::Bluetooth { address, .. } => {
                Self::Bluetooth(address.to_ascii_lowercase())
            }
        }
    }

    fn label(&self) -> String {
        match self {
            Self::Ethernet { address, serial } => match (address, serial) {
                (Some(address), Some(serial)) => format!("Ethernet {address}, serial {serial}"),
                (Some(address), None) => format!("Ethernet {address}"),
                (None, Some(serial)) => format!("Ethernet serial {serial}"),
                (None, None) => "Ethernet".to_owned(),
            },
            Self::Bluetooth(address) => format!("Bluetooth {address}"),
        }
    }

    fn find<'a>(&self, observations: &'a [Reading]) -> Option<&'a LiveSpot> {
        observations
            .iter()
            .find(|reading| match self {
                Self::Bluetooth(address) => {
                    reading.bluetooth
                        && crate::config::parse_bt_address(address)
                            == crate::config::parse_bt_address(&reading.address)
                }
                Self::Ethernet { address, serial } => {
                    !reading.bluetooth
                        && match serial {
                            Some(serial) => *serial == reading.serial,
                            None => address.as_ref() == Some(&reading.address),
                        }
                }
            })
            .map(|reading| &reading.spot)
    }
}

#[derive(Default)]
struct Confirmation {
    active: bool,
    consecutive: u32,
}

impl Confirmation {
    fn observe(&mut self, evidence: Option<bool>, confirm: u32, recover: u32) -> Option<bool> {
        if evidence != Some(!self.active) {
            self.consecutive = 0;
            return None;
        }
        let threshold = if self.active { recover } else { confirm };
        self.consecutive = self.consecutive.saturating_add(1);
        (self.consecutive >= threshold).then_some(!self.active)
    }
}

struct MeasuredYield {
    wh: f64,
    coverage: f64,
}

#[derive(Default)]
struct Energy {
    last: Option<(i64, f64)>,
    wh: f64,
    covered: i64,
}

impl Energy {
    fn measure(
        &mut self,
        now: i64,
        power: Option<f64>,
        interval: i64,
    ) -> Option<(i64, Option<MeasuredYield>)> {
        let hour = now.div_euclid(HOUR) * HOUR;
        let previous = self.last.replace((now, power.unwrap_or(f64::NAN)));
        let (then, last_power) = previous?;
        let continuous = (1..=interval + interval / 4).contains(&(now - then))
            && last_power.is_finite()
            && power.is_some();

        if now.div_euclid(HOUR) == then.div_euclid(HOUR) {
            if continuous {
                self.add(now - then, last_power, power.unwrap_or_default());
            }
            return None;
        }

        let adjacent = hour == then.div_euclid(HOUR) * HOUR + HOUR;
        let boundary_power = if continuous {
            let slope = (power.unwrap_or_default() - last_power) / (now - then) as f64;
            let at_boundary = last_power + slope * (hour - then) as f64;
            self.add(hour - then, last_power, at_boundary);
            Some(at_boundary)
        } else {
            None
        };
        let actual = (adjacent && self.covered >= HOUR * 9 / 10).then(|| MeasuredYield {
            wh: self.wh,
            coverage: self.covered as f64 / HOUR as f64,
        });
        self.wh = 0.0;
        self.covered = 0;
        if let (Some(boundary), Some(power)) = (boundary_power, power) {
            self.add(now - hour, boundary, power);
        }
        Some((hour - HOUR, actual))
    }

    fn add(&mut self, seconds: i64, start_w: f64, end_w: f64) {
        self.wh += (start_w + end_w) / 2.0 * seconds as f64 / HOUR as f64;
        self.covered += seconds;
    }
}

impl Monitor {
    pub(crate) async fn start(config: &Config, db: Arc<Db>, tz: Tz) -> Result<Option<Self>> {
        let settings = &config.alerts;
        let mut rules = Vec::new();
        let base = serde_json::json!([
            config.plant.name,
            config.plant.latitude,
            config.plant.longitude,
            config.service.timezone,
            config.service.interval,
            settings.production_start,
            settings.production_end,
            settings.start_margin_minutes,
            settings.confirm,
            settings.recover,
            settings
                .smtp
                .as_ref()
                .map(|smtp| (&smtp.sender, &smtp.recipients)),
        ]);
        for inverter in &config.inverters {
            let mut add = |kind, tracker: Option<u8>, identity: serde_json::Value| {
                let device = Device::new(&inverter.communication);
                let label = device.label();
                let target = match tracker {
                    Some(tracker) => format!("{} ({label}, DC {tracker})", inverter.name),
                    None => format!("{} ({label})", inverter.name),
                };
                rules.push(Rule {
                    key: serde_json::json!([base, inverter.name, label, identity]).to_string(),
                    target,
                    device,
                    kind,
                    state: Confirmation::default(),
                    energy: Energy::default(),
                });
            };
            if settings.missing_data {
                add(Kind::Device, None, serde_json::json!(["device"]));
                for channel in &settings.missing_trackers {
                    if channel.inverter == inverter.name {
                        add(
                            Kind::Tracker(channel.tracker),
                            Some(channel.tracker),
                            serde_json::json!(["tracker", channel.tracker]),
                        );
                    }
                }
            }
            if let Some(forecast) = settings
                .forecast
                .as_ref()
                .filter(|_| settings.underproduction)
            {
                for (index, target) in forecast.targets.iter().enumerate() {
                    if target.inverter == inverter.name {
                        add(
                            Kind::Yield {
                                index,
                                tracker: target.tracker,
                            },
                            target.tracker,
                            serde_json::json!([
                                "yield",
                                forecast.endpoint,
                                forecast.minimum_wh,
                                forecast.alarm_ratio,
                                forecast.recovery_ratio,
                                target
                            ]),
                        );
                    }
                }
            }
        }
        let keys: HashSet<_> = rules.iter().map(|rule| rule.key.clone()).collect();
        let active = db.reconcile_alerts(&keys).await?;
        if !settings.enabled() {
            return Ok(None);
        }
        for rule in &mut rules {
            rule.state.active = active.get(&rule.key).copied().unwrap_or_default();
        }

        let window = settings.window()?;
        let predictions = Predictions::default();
        let mut workers = Vec::new();
        if let Some(smtp) = &settings.smtp {
            let relay = smtp.transport()?;
            workers.push(tokio::spawn(mail::deliver(db.clone(), smtp.clone(), relay)));
        }
        if let Some(forecast) = settings
            .forecast
            .as_ref()
            .filter(|_| settings.underproduction)
        {
            workers.push(tokio::spawn(forecast::refresh(
                forecast.clone(),
                config.plant.clone(),
                predictions.clone(),
            )));
        }
        Ok(Some(Self {
            db,
            rules,
            settings: settings.clone(),
            plant: config.plant.clone(),
            window,
            tz,
            interval: config.service.interval as i64,
            last_day: None,
            predictions,
            workers,
        }))
    }

    pub(crate) fn skip(&mut self) {
        self.last_day = None;
        for rule in &mut self.rules {
            rule.state.consecutive = 0;
            rule.energy = Energy::default();
        }
    }

    pub(crate) async fn observe(&mut self, now: i64, queued_at: i64, readings: &[Reading]) {
        let in_window = production_window(
            now,
            self.tz,
            &self.plant,
            self.window,
            self.settings.start_margin_minutes,
        );
        let day = DateTime::from_timestamp(now, 0)
            .expect("current poll timestamp")
            .with_timezone(&self.tz)
            .date_naive();
        let new_day = self.last_day.replace(day).is_some_and(|last| day != last);
        let Some(smtp) = &self.settings.smtp else {
            return;
        };
        // Clone the small rolling forecast index so the worker can refresh
        // while transitions are written to the database.
        let predictions = self.predictions.read().await.clone();
        let forecast = self.settings.forecast.as_ref();
        for rule in &mut self.rules {
            if !in_window || new_day {
                rule.state.consecutive = 0;
            }
            let spot = rule.device.find(readings);
            let result = match rule.kind {
                Kind::Device if in_window => Some((
                    Some(!spot.is_some_and(|s| s.received)),
                    "No current live spot data".to_string(),
                )),
                Kind::Tracker(tracker) if in_window => Some((
                    spot.filter(|s| s.received)
                        .map(|s| !s.tracker_w.contains_key(&tracker)),
                    format!("No current power value for DC tracker {tracker}"),
                )),
                Kind::Yield { index, tracker } => {
                    let power = spot
                        .and_then(|spot| match tracker {
                            None => spot.ac_w(),
                            Some(tracker) => spot.tracker_w.get(&tracker).copied().map(i64::from),
                        })
                        .filter(|watts| *watts >= 0);
                    let power = power.filter(|_| in_window).map(|watts| watts as f64);
                    rule.energy
                        .measure(now, power, self.interval)
                        .map(|(hour, actual)| {
                            compare(
                                hour,
                                actual,
                                &predictions,
                                index,
                                forecast.expect("validated forecast"),
                            )
                        })
                }
                _ => None,
            };
            let Some((evidence, detail)) = result else {
                continue;
            };
            let Some(active) = rule.state.observe(
                evidence,
                self.settings.confirm.unwrap_or(3),
                self.settings.recover.unwrap_or(2),
            ) else {
                continue;
            };
            let kind = match rule.kind {
                Kind::Device | Kind::Tracker(_) => "Missing live data",
                Kind::Yield { .. } => "PV underproduction",
            };
            let event = if active { "Alert" } else { "Recovery" };
            let detail = match (active, rule.kind) {
                (false, Kind::Device | Kind::Tracker(_)) => {
                    "Current live data received again".into()
                }
                _ => detail,
            };
            let subject = format!("[smalog] {event} - {kind}");
            let time = DateTime::from_timestamp(now, 0)
                .expect("current poll timestamp")
                .with_timezone(&self.tz);
            let body = format!(
                "Plant: {}\nTarget: {}\nEvent: {event} - {kind}\nTime: {time}\n\n{detail}\n",
                self.plant.name, rule.target
            );
            match self
                .db
                .transition_alert(
                    &rule.key,
                    active,
                    &smtp.recipients,
                    &subject,
                    &body,
                    queued_at,
                )
                .await
            {
                Ok(()) => {
                    rule.state.active = active;
                    rule.state.consecutive = 0;
                }
                Err(error) => tracing::warn!(%error, "could not persist PV alert transition"),
            }
        }
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        for worker in &self.workers {
            worker.abort();
        }
    }
}

fn production_window(
    now: i64,
    tz: Tz,
    plant: &crate::config::PlantConfig,
    explicit: Option<(NaiveTime, NaiveTime)>,
    margin: u32,
) -> bool {
    let local = DateTime::from_timestamp(now, 0)
        .expect("current poll timestamp")
        .with_timezone(&tz);
    if let Some((start, end)) = explicit {
        return local.time() >= start && local.time() < end;
    }
    let sun = daylight::sun_times(plant.latitude, plant.longitude, local.date_naive(), tz);
    let hour = f64::from(local.num_seconds_from_midnight()) / 3600.0;
    let margin = f64::from(margin) / 60.0;
    hour >= sun.sunrise + margin && hour < sun.sunset - margin
}

fn compare(
    hour: i64,
    actual: Option<MeasuredYield>,
    predictions: &BTreeMap<i64, Vec<Option<Expectation>>>,
    index: usize,
    settings: &config::ForecastConfig,
) -> (Option<bool>, String) {
    let expected = predictions
        .get(&hour)
        .and_then(|values| values.get(index))
        .copied()
        .flatten();
    let Some((actual, expected)) = actual
        .zip(expected)
        .filter(|(_, prediction)| prediction.wh >= settings.minimum_wh)
    else {
        return (None, String::new());
    };
    let actual_wh = actual.wh / actual.coverage;
    let coverage = actual.coverage * 100.0;
    let ratio = actual_wh / expected.wh;
    let evidence = if ratio < settings.alarm_ratio {
        Some(true)
    } else if ratio >= settings.recovery_ratio {
        Some(false)
    } else {
        None
    };
    let timestamp = |epoch| DateTime::from_timestamp(epoch, 0).expect("valid forecast timestamp");
    (evidence, format!(
        "Period: {} to {}\nEstimated yield from live samples: {actual_wh:.0} Wh ({coverage:.0}% coverage)\nForecast yield: {:.0} Wh\nForecast model run: {}",
        timestamp(hour), timestamp(hour + HOUR), expected.wh, timestamp(expected.issued),
    ))
}

#[cfg(test)]
mod tests;
