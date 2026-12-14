use std::collections::HashSet;
use std::time::Duration;

use chrono::NaiveTime;
use lettre::message::Mailbox;
use lettre::transport::smtp::authentication::Credentials;
use lettre::{AsyncSmtpTransport, Tokio1Executor};
use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::{Error, Result};

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AlertsConfig {
    pub missing_data: bool,
    pub underproduction: bool,
    pub smtp: Option<SmtpConfig>,
    pub production_start: Option<String>,
    pub production_end: Option<String>,
    pub start_margin_minutes: u32,
    pub confirm: Option<u32>,
    pub recover: Option<u32>,
    pub missing_trackers: Vec<Channel>,
    pub forecast: Option<ForecastConfig>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SmtpConfig {
    pub host: String,
    pub port: Option<u16>,
    #[serde(default)]
    pub starttls: bool,
    pub sender: String,
    pub recipients: Vec<String>,
    pub username: Option<String>,
    pub password: Option<String>,
}

impl std::fmt::Debug for SmtpConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SmtpConfig").finish_non_exhaustive()
    }
}

impl SmtpConfig {
    pub(crate) fn transport(&self) -> Result<AsyncSmtpTransport<Tokio1Executor>> {
        let mut builder = if self.starttls {
            AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&self.host)
        } else {
            AsyncSmtpTransport::<Tokio1Executor>::relay(&self.host)
        }
        .map_err(|_| invalid("invalid SMTP relay host"))?
        .timeout(Some(Duration::from_secs(15)));
        if let Some(port) = self.port {
            builder = builder.port(port);
        }
        if let (Some(user), Some(password)) = (&self.username, &self.password) {
            builder = builder.credentials(Credentials::new(user.clone(), password.clone()));
        }
        Ok(builder.build())
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Channel {
    pub inverter: String,
    pub tracker: u8,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForecastConfig {
    pub endpoint: Option<String>,
    pub api_key: Option<String>,
    pub minimum_wh: f64,
    pub alarm_ratio: f64,
    pub recovery_ratio: f64,
    pub targets: Vec<ForecastTarget>,
}

impl std::fmt::Debug for ForecastConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ForecastConfig").finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ForecastTarget {
    pub inverter: String,
    pub tracker: Option<u8>,
    pub ac_limit_w: Option<f64>,
    pub arrays: Vec<PvArray>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PvArray {
    pub capacity_wp: f64,
    pub tilt: f64,
    pub azimuth: f64,
    pub efficiency: f64,
}

pub(crate) fn invalid(message: &str) -> Error {
    Error::Config(format!("alerts: {message}"))
}

impl AlertsConfig {
    pub(crate) fn enabled(&self) -> bool {
        self.missing_data || self.underproduction
    }

    pub(crate) fn window(&self) -> Result<Option<(NaiveTime, NaiveTime)>> {
        match (&self.production_start, &self.production_end) {
            (None, None) => Ok(None),
            (Some(start), Some(end)) => {
                let parse = |value| {
                    NaiveTime::parse_from_str(value, "%H:%M")
                        .map_err(|_| invalid("production times must use HH:MM"))
                };
                let (start, end) = (parse(start)?, parse(end)?);
                if start >= end {
                    return Err(invalid("production_start must be before production_end"));
                }
                Ok(Some((start, end)))
            }
            _ => Err(invalid("set both production_start and production_end")),
        }
    }

    pub(crate) fn validate(&self, config: &Config) -> Result<()> {
        if !self.enabled() {
            return Ok(());
        }
        let smtp = self
            .smtp
            .as_ref()
            .ok_or_else(|| invalid("SMTP settings required"))?;
        let mut unique = HashSet::new();
        if smtp.host.trim().is_empty()
            || smtp.sender.parse::<Mailbox>().is_err()
            || smtp.recipients.is_empty()
            || smtp.recipients.iter().any(|address| {
                address
                    .parse::<Mailbox>()
                    .map_or(true, |m| !unique.insert(m.email.to_string()))
            })
            || smtp.port == Some(0)
            || smtp.username.is_some() != smtp.password.is_some()
        {
            return Err(invalid("invalid sender, recipients or SMTP settings"));
        }
        smtp.transport()?;
        let plant = &config.plant;
        let has_location = plant.latitude.is_finite()
            && plant.longitude.is_finite()
            && (plant.latitude != 0.0 || plant.longitude != 0.0);
        if self.window()?.is_none() && !has_location {
            return Err(invalid(
                "set a production window or valid plant coordinates",
            ));
        }
        if self.confirm == Some(0) || self.recover == Some(0) || self.start_margin_minutes > 360 {
            return Err(invalid("invalid confirmation count or daylight margin"));
        }
        let known = |name| config.inverters.iter().any(|device| device.name == name);
        let mut channels = HashSet::new();
        if self.missing_data
            && self.missing_trackers.iter().any(|channel| {
                channel.tracker == 0
                    || !known(channel.inverter.as_str())
                    || !channels.insert((channel.inverter.as_str(), channel.tracker))
            })
        {
            return Err(invalid(
                "missing_trackers must identify unique configured DC trackers",
            ));
        }
        if !self.underproduction {
            return Ok(());
        }
        let forecast = self
            .forecast
            .as_ref()
            .ok_or_else(|| invalid("forecast settings required"))?;
        let mut targets = HashSet::new();
        if !has_location
            || config.service.interval > 1800
            || forecast.targets.is_empty()
            || !positive(forecast.minimum_wh)
            || !(0.0 < forecast.alarm_ratio
                && forecast.alarm_ratio < forecast.recovery_ratio
                && forecast.recovery_ratio <= 1.0)
            || forecast.targets.iter().any(|target| {
                !known(target.inverter.as_str())
                    || !targets.insert((target.inverter.as_str(), target.tracker))
                    || match target.tracker {
                        Some(tracker) => tracker == 0 || target.ac_limit_w.is_some(),
                        None => !target.ac_limit_w.is_some_and(positive),
                    }
                    || target.arrays.is_empty()
                    || target.arrays.iter().any(|array| {
                        !positive(array.capacity_wp)
                            || !(0.0..=90.0).contains(&array.tilt)
                            || !(-180.0..=180.0).contains(&array.azimuth)
                            || !(positive(array.efficiency) && array.efficiency <= 1.0)
                    })
            })
        {
            return Err(invalid(
                "invalid forecast coordinates, poll interval, thresholds or target",
            ));
        }
        forecast.url()?;
        Ok(())
    }
}

impl ForecastConfig {
    pub(crate) fn url(&self) -> Result<reqwest::Url> {
        let url = reqwest::Url::parse(
            self.endpoint
                .as_deref()
                .unwrap_or("https://single-runs-api.open-meteo.com/v1/forecast"),
        )
        .map_err(|_| invalid("invalid forecast endpoint"))?;
        if url.scheme() != "https"
            || url.host().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(invalid(
                "forecast endpoint must be an HTTPS URL without credentials or query",
            ));
        }
        Ok(url)
    }
}

fn positive(value: f64) -> bool {
    value.is_finite() && value > 0.0
}
