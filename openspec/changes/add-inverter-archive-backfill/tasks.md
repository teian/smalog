## 1. Archive collection

- [x] 1.1 Share date-scoped day and month requests with the existing SMA Data 2+ collector, including offset handling and a read-only session path.
- [x] 1.2 Preserve every successfully decoded month through regular collection and storage, including a failed window between successful months.
- [x] 1.3 Validate five-minute intervals and daily deltas against local dates, adjacent counters, gaps, resets and daylight-saving transitions.

## 2. Storage and command

- [x] 2.1 Read existing per-inverter archive coverage and add transactional gap-only writes for SQLite and PostgreSQL. Verify the effect on daily rollups and existing history queries.
- [x] 2.2 Add the CLI scope validation, five-minute-first plan, preview and explicit apply flow. Report conflicts, remaining gaps, empty replies, failures and committed records per inverter.
- [x] 2.3 Document preview, apply, retry behavior, local date boundaries, and exclusive Bluetooth adapter access.

## 3. Verification

- [x] 3.1 Exercise partial windows, the first day of a month, empty and failed replies, preview with no writes, stored zeros, conflict preservation, concurrent inserts and safe retry.
- [x] 3.2 Verify history visibility after import on both storage backends.
- [ ] 3.3 Preview a short recent range and an older month on the SB 2500 and SB 5000TL HC. Record which windows actually return usable history.

On 2026-12-15 the read-only preview found 88 five-minute records and one daily yield for 2026-12-14 on the SB 2500. July 2025 returned no usable daily yields. Both previews hit RFCOMM error 112 on the SB 5000TL HC, so its live archive coverage remains unverified.

## 4. Dashboard operation

- [x] 4.1 Share structured run progress and reports between the CLI and service. Serialize archive jobs with regular polling and expose same-origin endpoints for starting and reading the latest job.
- [x] 4.2 Add the System archive tab for inverter and date selection, preview, explicit import, progress and the report.
- [x] 4.3 Verify request validation, duplicate starts, transport coordination and dashboard navigation and reload.
