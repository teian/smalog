use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::Deserialize;
use tokio::sync::RwLock;

use super::config::{ForecastConfig, ForecastTarget, PvArray};
use crate::config::PlantConfig;

pub(super) const HOUR: i64 = 3600;
const MAX_RUN_AGE: i64 = 24 * HOUR;

#[derive(Clone, Copy, Debug)]
pub(super) struct Expectation {
    pub issued: i64,
    pub wh: f64,
}

pub(super) type Predictions = Arc<RwLock<BTreeMap<i64, Vec<Option<Expectation>>>>>;

#[derive(Deserialize)]
struct ForecastResponse {
    hourly: Hourly,
}

#[derive(Deserialize)]
struct Hourly {
    time: Vec<i64>,
    global_tilted_irradiance: Vec<Option<f64>>,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Orientation(u64, u64);

impl From<&PvArray> for Orientation {
    fn from(array: &PvArray) -> Self {
        Self(array.tilt.to_bits(), array.azimuth.to_bits())
    }
}

type Irradiance = BTreeMap<Orientation, BTreeMap<i64, f64>>;

pub(super) async fn refresh(config: ForecastConfig, plant: PlantConfig, predictions: Predictions) {
    // The explicit run identifies model initialization. A successful response
    // must also have arrived before the evaluated hour started.
    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .build()
    else {
        tracing::warn!("could not initialize weather forecast client");
        return;
    };
    loop {
        let start = Utc::now().timestamp();
        let latest = (start - 8 * HOUR).div_euclid(6 * HOUR) * 6 * HOUR;
        let mut available = false;
        for issued in [latest, latest - 6 * HOUR] {
            let irradiance = fetch_run(&client, &config, &plant, issued).await;
            if irradiance.is_empty() {
                continue;
            }
            let received = Utc::now().timestamp();
            let first = (received.div_euclid(HOUR) + 1) * HOUR;
            let mut store = predictions.write().await;
            store.retain(|hour, _| *hour >= received - 2 * HOUR);
            for hour in (first..issued + MAX_RUN_AGE).step_by(HOUR as usize) {
                let targets = store
                    .entry(hour)
                    .or_insert_with(|| vec![None; config.targets.len()]);
                for (value, target) in targets.iter_mut().zip(&config.targets) {
                    if value.is_some_and(|existing| existing.issued > issued) {
                        continue;
                    }
                    if let Some(wh) = expected_wh(target, &irradiance, hour) {
                        *value = Some(Expectation { issued, wh });
                        available = true;
                    }
                }
            }
            if available {
                break;
            }
        }
        if !available {
            tracing::warn!("no usable PV weather forecast received");
        }
        tokio::time::sleep(Duration::from_secs(if available { 1800 } else { 300 })).await;
    }
}

async fn fetch_run(
    client: &reqwest::Client,
    config: &ForecastConfig,
    plant: &PlantConfig,
    issued: i64,
) -> Irradiance {
    let run = DateTime::from_timestamp(issued, 0)
        .expect("current model timestamp")
        .format("%Y-%m-%dT%H:%M")
        .to_string();
    let Ok(endpoint) = config.url() else {
        return BTreeMap::new();
    };
    let mut irradiance = BTreeMap::new();
    for array in config.targets.iter().flat_map(|target| &target.arrays) {
        let key = Orientation::from(array);
        if irradiance.contains_key(&key) {
            continue;
        }
        let query = [
            ("latitude", plant.latitude.to_string()),
            ("longitude", plant.longitude.to_string()),
            ("tilt", array.tilt.to_string()),
            ("azimuth", array.azimuth.to_string()),
            ("models", "ecmwf_ifs".into()),
            ("run", run.clone()),
            ("hourly", "global_tilted_irradiance".into()),
            ("timeformat", "unixtime".into()),
            ("timezone", "GMT".into()),
            ("forecast_days", "3".into()),
        ];
        let mut request = client.get(endpoint.clone()).query(&query);
        if let Some(key) = &config.api_key {
            request = request.query(&[("apikey", key)]);
        }
        let Ok(response) = request
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
        else {
            continue;
        };
        let Ok(data) = response.json::<ForecastResponse>().await else {
            continue;
        };
        let Hourly {
            time,
            global_tilted_irradiance,
        } = data.hourly;
        if time.len() != global_tilted_irradiance.len() {
            continue;
        }
        let series = time
            .into_iter()
            .zip(global_tilted_irradiance)
            .filter_map(|(end, watts)| {
                let watts = watts.filter(|value| (0.0..=2000.0).contains(value))?;
                Some((end.checked_sub(HOUR)?, watts))
            })
            .collect();
        irradiance.insert(key, series);
    }
    irradiance
}

fn expected_wh(target: &ForecastTarget, irradiance: &Irradiance, hour: i64) -> Option<f64> {
    let mut wh = 0.0;
    for array in &target.arrays {
        let watts = irradiance.get(&array.into())?.get(&hour)?;
        wh += watts / 1000.0 * array.capacity_wp * array.efficiency;
    }
    wh = wh.min(target.ac_limit_w.unwrap_or(f64::INFINITY));
    wh.is_finite().then_some(wh)
}
