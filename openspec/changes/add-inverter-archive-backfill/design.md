## Context

The SMA Data 2+ collector decodes five-minute cumulative energy counters and monthly responses containing daily closing counters. It keeps only one decoded month per inverter in regular collection. The existing storage and history APIs already support five-minute archive samples and daily yields.

## Goals / Non-Goals

**Goals**

- Recover available energy history per inverter and make gaps visible to the operator.
- Preserve stored values and commit each validated archive window independently.
- Use the existing history views for recovered data.

**Non-goals**

- Event import and historical spot telemetry reconstruction.

## Decisions

1. **Operator CLI.** Use a dedicated `backfill-archive` subcommand with inclusive `--from` and `--to` dates, one configured inverter or explicit `--all`, and preview by default. An explicit `--apply` writes data. Validate the entire selection before connecting. Reuse connection configuration, selectors, authentication and decoders. Use read-only archive sessions with no clock synchronization. Document running the command during feed-in with exclusive access to the Bluetooth adapter.
2. **Process five-minute windows first.** Plan against stored archive slots and daily yields using the plant time zone. Restrict five-minute requests to the intersection of the selected range and the recent 63 completed local days. This is a request limit based on SMA's documented capacity. The actual history depends on device replies. Skip complete windows and report unresolved slots without interpreting absent overnight records as measured zero. Read a window boundary counter when necessary to calculate the first interval.
3. **Process missing daily yields by month.** Request each relevant calendar month with the preceding closing counter when available. Derive a yield from consecutive local-day closing counters. Validate the returned dates after the device offset correction, and reject negative deltas, gaps between closing counters and invalid timestamps. Persist only dates within the selected range. Carry the month identity and decoded records through the collector so a later month cannot overwrite an earlier result. Use the same month handling for regular collection.
4. **Insert against the canonical archive keys.** Reuse the current archive tables and write each validated window transactionally. Enforce gap-only writes at the database statement so a concurrent insert wins over a stale preview. A row containing a valid value, including zero, is occupied. Prefer existing precedence rules when integrating imports with derived daily rollups, and ensure derived data cannot replace a preserved archive value. Mark imported daily yields in the canonical table so a later rollup or regular monthly write cannot replace them. The history API includes intervals that have archive power without spot telemetry. Re-running the same selection skips committed records and can retry unresolved windows.
5. **Report actual coverage.** Report by inverter and window, including records that would be inserted or were inserted, matches, conflicts, remaining gaps, and empty or failed device responses. Keep actual zero, missing data and unavailable data distinguishable. Use a failed exit status for operational errors and retain committed work from successful windows.

6. **Dashboard job.** Share the CLI importer and its structured window results. The service keeps one queued or running job and the latest report in memory. An exclusive transport guard coordinates jobs and scheduled polls. Serve the job endpoints without the read APIs’ permissive CORS policy. The System tab polls progress and presents counts, conflicts and failures.

## Risks / Trade-offs

- Piggy-Back retention and historical clock synchronization affect archive coverage. A successful empty reply leaves an unresolved gap.
- Device month offsets and daylight-saving transitions can move records across dates. Validate against local day boundaries and cover both clock changes in tests.
- A preview and a later apply can see different records. Recheck storage at write time and report the applied outcome.
- Bluetooth sessions can interfere with regular polling. Document an exclusive-access maintenance run and reuse one session per configured connection where feasible.

## Migration Plan

Ship an additive migration that marks imported daily yields. Older rows retain their current maintenance behavior. Validate against SQLite and PostgreSQL. Verify a short preview on both inverter models before the first live import. Recovered records use the existing history tables. Keep a pre-upgrade backup to restore the previous executable and schema together.

## Open Questions

- The oldest retrievable date on each installed inverter will be established by archive responses during deployment verification.
