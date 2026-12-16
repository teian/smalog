## ADDED Requirements

### Requirement: Scope and preview an inverter archive import

SMAlog SHALL provide an on-demand command that accepts a configured inverter selection and a bounded range of completed dates in the configured plant time zone. It SHALL validate the selection before contacting the devices and default to a preview that makes no persistent changes. Applying an import SHALL require an explicit write option.

#### Scenario: Preview a single inverter
- **WHEN** an operator previews a valid date range for one configured inverter
- **THEN** the command reads only the selected inverter's requested energy archives and reports the available records, conflicts and remaining gaps without modifying storage or inverter settings

#### Scenario: Reject invalid scope
- **WHEN** the dates are reversed, the range includes an unfinished day, or the inverter selection is invalid
- **THEN** the command rejects the scope before starting an inverter session

### Requirement: Recover five-minute production history

SMAlog SHALL fetch missing five-minute energy history before daily totals and SHALL limit five-minute queries to the requested dates within the device archive request horizon. It SHALL derive interval power only from valid adjacent cumulative readings and SHALL leave unsupported intervals absent.

#### Scenario: A partially recorded day has a valid archive response
- **WHEN** missing intervals have valid aligned counter readings in the day archive
- **THEN** the import recovers those intervals and reports preserved existing values separately

#### Scenario: The inverter does not supply usable intervals
- **WHEN** the archive is empty, the reply is outside the requested day, or the counter sequence has a gap or reset
- **THEN** the affected intervals remain missing and the report identifies the affected window

### Requirement: Recover daily yields across month boundaries

SMAlog SHALL fetch the months needed for missing daily yields and SHALL use consecutive closing counters to derive daily yield, accounting for the inverter's timestamp offset and the configured local dates. If the preceding closing counter is unavailable, the affected daily yield SHALL remain missing. Regular multi-month collection SHALL make every successfully decoded month's valid results available to storage.

#### Scenario: Derive the first day of a month
- **WHEN** closing counters for the last day of the previous month and the first day of the requested month are available
- **THEN** their difference is eligible for import as the requested first day's yield and the baseline outside the requested range is not imported

#### Scenario: A multi-month request partially succeeds
- **WHEN** two month windows return valid daily records and another window fails
- **THEN** the results of both successful months remain available for storage and the failed window is reported separately

### Requirement: Preserve existing history and support retry

SMAlog SHALL persist validated records per window under their canonical inverter and time keys, filling gaps only. It SHALL preserve occupied values including zero, identify differing values as conflicts, and expose inserted archive data through existing history queries. The report SHALL distinguish device errors from valid replies without usable records.

#### Scenario: Existing data conflicts with the archive
- **WHEN** a record exists at the same key during apply, including a record inserted since preview
- **THEN** the existing record is preserved and a differing archive value is reported as a conflict

#### Scenario: Retry after partial completion
- **WHEN** a partially successful import is run again with the same scope
- **THEN** the previously committed records remain intact without duplicates and the command can fill gaps that are now recoverable

### Requirement: Start and monitor an archive run in the dashboard

The System area SHALL allow an operator to select configured inverters and completed local dates, start a preview or an explicit import, and monitor the active job. The dashboard SHALL show its state, current inverter and archive window, and the same per-window results produced by the CLI. The latest report SHALL remain accessible after navigating away or reloading the dashboard while the service is running.

#### Scenario: An operator starts a preview and reloads the page
- **WHEN** an operator starts a preview and reloads the dashboard
- **THEN** the dashboard resumes displaying the active run or its completed report and no records are written

#### Scenario: Two operators try to start jobs
- **WHEN** a second job is requested while a job is queued or running
- **THEN** the service rejects the second request and keeps the first job visible

#### Scenario: A scheduled poll overlaps an archive run
- **WHEN** the archive job and regular polling contend for the device connections
- **THEN** they do not use the transports concurrently and regular polling resumes when the archive job releases them
