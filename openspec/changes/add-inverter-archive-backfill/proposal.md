## Why

SMAlog can recover missing production history from inverter archives. Regular collection only requests the current day for five-minute data, and multi-month collection currently replaces each inverter's previous response as it advances through the months.

## What Changes

- Add an on-demand CLI backfill for selected configured inverters and a bounded range of completed local dates.
- Fetch missing five-minute energy history first, then recover missing daily yields by month.
- Preview available records, gaps, and conflicts before applying changes. Preserve existing records and report the outcome per inverter.
- Correct regular multi-month collection so that all successfully decoded months reach storage.

- Add a System dashboard tab that starts jobs and follows progress and results.

## Capabilities

### New Capabilities

- `inverter-archive-backfill` covers archive retrieval, preview, gap-only persistence, and reliable multi-month collection.

### Modified Capabilities

## Impact

The Rust CLI, web service and dashboard, SMA Data 2+ collector, SQLite and PostgreSQL storage, and operator documentation are affected. Imported data feeds the existing energy history. The scope covers energy archives. Event import and reconstruction of spot telemetry are outside this change.
