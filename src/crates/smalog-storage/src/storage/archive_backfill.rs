use std::collections::BTreeMap;

use super::*;

pub type ArchiveValues<K> = BTreeMap<K, (Option<i64>, Option<i64>)>;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ArchiveImport {
    pub inserted: usize,
    pub matched: usize,
    pub conflicts: usize,
}

const ENERGY_INSERT: &str = "INSERT INTO inverter_energy_samples
    (inverter_id,measured_at,total_energy_wh,power_w) VALUES ($1,$2,$3,CAST($4 AS INTEGER))
    ON CONFLICT (inverter_id,measured_at) DO UPDATE SET
        total_energy_wh=EXCLUDED.total_energy_wh, power_w=EXCLUDED.power_w
    WHERE (inverter_energy_samples.total_energy_wh IS NULL OR inverter_energy_samples.power_w IS NULL)
        AND (inverter_energy_samples.total_energy_wh IS NULL OR inverter_energy_samples.total_energy_wh=EXCLUDED.total_energy_wh)
        AND (inverter_energy_samples.power_w IS NULL OR inverter_energy_samples.power_w=EXCLUDED.power_w)";
const ENERGY_SELECT: &str = "SELECT total_energy_wh,CAST(power_w AS BIGINT)
    FROM inverter_energy_samples WHERE inverter_id=$1 AND measured_at=$2";

const YIELD_INSERT: &str = "INSERT INTO inverter_daily_yields
    (inverter_id,yield_date,total_energy_wh,daily_energy_wh,updated_at,is_complete,archive_backfilled)
    VALUES ($1,$2,$3,$4,$5,1,1)
    ON CONFLICT (inverter_id,yield_date) DO UPDATE SET
        total_energy_wh=EXCLUDED.total_energy_wh, daily_energy_wh=EXCLUDED.daily_energy_wh,
        updated_at=EXCLUDED.updated_at, is_complete=1, archive_backfilled=1
    WHERE inverter_daily_yields.daily_energy_wh IS NULL
        AND (inverter_daily_yields.total_energy_wh IS NULL OR inverter_daily_yields.total_energy_wh=EXCLUDED.total_energy_wh)";
const YIELD_SELECT: &str = "SELECT total_energy_wh,daily_energy_wh
    FROM inverter_daily_yields WHERE inverter_id=$1 AND yield_date=$2";

macro_rules! import_window {
    ($pool:expr, $serial:expr, $values:expr, $insert:expr, $select:expr $(, $now:expr)?) => {{
        let mut report = ArchiveImport::default();
        let mut tx = $pool.begin().await?;
        let serial = i64::from($serial);
        sqlx::query("INSERT INTO inverters (serial_number) VALUES ($1)
                     ON CONFLICT (serial_number) DO NOTHING")
            .bind(serial).execute(&mut *tx).await?;
        let inverter_id: i64 = sqlx::query_scalar("SELECT inverter_id FROM inverters WHERE serial_number=$1")
            .bind(serial).fetch_one(&mut *tx).await?;
        for (key, energy, value) in $values {
            let inserted = sqlx::query(sqlx::AssertSqlSafe($insert))
                .bind(inverter_id).bind(&key).bind(energy).bind(value)
                $(.bind($now))?
                .execute(&mut *tx).await?.rows_affected() != 0;
            if inserted {
                report.inserted += 1;
            } else {
                let found: (Option<i64>, Option<i64>) = sqlx::query_as(sqlx::AssertSqlSafe($select))
                    .bind(inverter_id).bind(&key).fetch_one(&mut *tx).await?;
                if found == (Some(energy), Some(value)) {
                    report.matched += 1;
                } else {
                    report.conflicts += 1;
                }
            }
        }
        tx.commit().await?;
        Ok(report)
    }};
}

impl Db {
    /// Open an existing database without migrations, metadata writes or file creation.
    pub async fn open_archive_preview(url: &str, tz: Tz) -> Result<Self> {
        let db = if url.starts_with("sqlite:") {
            let options = SqliteConnectOptions::from_str(url)?
                .read_only(true)
                .create_if_missing(false)
                .busy_timeout(Duration::from_secs(2));
            Self::Sqlite {
                pool: SqlitePoolOptions::new()
                    .max_connections(1)
                    .connect_with(options)
                    .await?,
                timezone: tz,
                statistics_poll_interval_s: None,
            }
        } else {
            Self::Postgres {
                pool: PgPoolOptions::new()
                    .max_connections(1)
                    .after_connect(|conn, _| {
                        Box::pin(async move {
                            sqlx::query("SET default_transaction_read_only TO on")
                                .execute(conn)
                                .await?;
                            Ok(())
                        })
                    })
                    .connect(url)
                    .await?,
                timezone: tz,
                statistics_poll_interval_s: None,
            }
        };
        let stored = db.get_config("plant_timezone").await?;
        if stored.as_deref() != Some(tz.name()) {
            return Err(Error::InvalidCanonicalValue(
                "configured plant timezone does not match the database timezone".into(),
            ));
        }
        Ok(db)
    }

    pub async fn archive_energy_coverage(
        &self,
        serial: u32,
        start: i64,
        end: i64,
    ) -> Result<ArchiveValues<i64>> {
        with_pool!(self, |pool| {
            let rows: Vec<(i64, Option<i64>, Option<i64>)> = sqlx::query_as(
                "SELECT measured_at,total_energy_wh,CAST(power_w AS BIGINT)
                 FROM inverter_energy_samples JOIN inverters USING(inverter_id)
                 WHERE serial_number=$1 AND measured_at >= $2 AND measured_at < $3",
            )
            .bind(i64::from(serial))
            .bind(start)
            .bind(end)
            .fetch_all(pool)
            .await?;
            Ok(rows
                .into_iter()
                .map(|(key, energy, value)| (key, (energy, value)))
                .collect())
        })
    }

    pub async fn archive_yield_coverage(
        &self,
        serial: u32,
        start: NaiveDate,
        end: NaiveDate,
    ) -> Result<ArchiveValues<String>> {
        const SQL: &str = "SELECT CAST(yield_date AS TEXT),total_energy_wh,daily_energy_wh
            FROM inverter_daily_yields JOIN inverters USING(inverter_id)
            WHERE serial_number=$1 AND yield_date >= $2 AND yield_date < $3";
        let rows: Vec<(String, Option<i64>, Option<i64>)> = match self {
            Self::Sqlite { pool, .. } => {
                sqlx::query_as(SQL)
                    .bind(i64::from(serial))
                    .bind(start.to_string())
                    .bind(end.to_string())
                    .fetch_all(pool)
                    .await?
            }
            Self::Postgres { pool, .. } => {
                sqlx::query_as(SQL)
                    .bind(i64::from(serial))
                    .bind(start)
                    .bind(end)
                    .fetch_all(pool)
                    .await?
            }
        };
        Ok(rows
            .into_iter()
            .map(|(key, energy, value)| (key, (energy, value)))
            .collect())
    }

    pub async fn import_archive_energy(
        &self,
        serial: u32,
        samples: &[InverterEnergySample],
    ) -> Result<ArchiveImport> {
        if samples.is_empty() {
            return Ok(ArchiveImport::default());
        }
        with_pool!(self, |pool| {
            let values = samples.iter().map(|sample| {
                (
                    sample.measured_at.get(),
                    sample.total_energy.get(),
                    i64::from(sample.power.get()),
                )
            });
            import_window!(pool, serial, values, ENERGY_INSERT, ENERGY_SELECT)
        })
    }

    pub async fn import_archive_yield(
        &self,
        serial: u32,
        samples: &[(NaiveDate, InverterDailyYield)],
    ) -> Result<ArchiveImport> {
        if samples.is_empty() {
            return Ok(ArchiveImport::default());
        }
        let now = Utc::now().timestamp();
        let values = samples
            .iter()
            .map(|(date, sample)| (*date, sample.total_energy.get(), sample.daily_energy.get()));
        match self {
            Self::Sqlite { pool, .. } => import_window!(
                pool,
                serial,
                values.map(|(date, total, daily)| (date.to_string(), total, daily)),
                YIELD_INSERT,
                YIELD_SELECT,
                now
            ),
            Self::Postgres { pool, .. } => {
                import_window!(pool, serial, values, YIELD_INSERT, YIELD_SELECT, now)
            }
        }
    }
}
