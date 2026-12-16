import { useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import {
  fetchArchiveStatus,
  startArchive,
  type ArchiveStatus,
  type ArchiveWindow,
} from "@/lib/api";
import { useI18n } from "@/lib/i18n";

const stateLabels = {
  queued: "archiveQueued",
  running: "archiveRunning",
  complete: "archiveComplete",
  failed: "archiveFailed",
} as const;

const archiveKinds = {
  connection: "archiveConnection",
  fiveMinute: "archiveFiveMinute",
  dailyYield: "archiveDailyYield",
} as const;

const outcomeLabels = {
  complete: "archiveComplete",
  alreadyComplete: "archiveAlreadyComplete",
  empty: "archiveNoRecords",
  outsideHorizon: "archiveOutsideHorizon",
  failed: "archiveFailed",
} as const;

const control = "min-h-9 rounded-md border bg-background px-2 py-1 text-sm";

export function ArchiveBackfillView() {
  const { t, locale } = useI18n();
  const [status, setStatus] = useState<ArchiveStatus | null>(null);
  const [readError, setReadError] = useState<string | null>(null);
  const [startError, setStartError] = useState<string | null>(null);
  const [inverter, setInverter] = useState("");
  const [from, setFrom] = useState<string | null>(null);
  const [to, setTo] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const revision = useRef(0);

  useEffect(() => {
    const abort = new AbortController();
    let timer: ReturnType<typeof setTimeout>;
    async function refresh() {
      const current = revision.current;
      try {
        const result = await fetchArchiveStatus(abort.signal);
        if (!abort.signal.aborted && current === revision.current) {
          setStatus(result);
          setReadError(null);
        }
      } catch (error) {
        if (!abort.signal.aborted) setReadError(String(error));
      } finally {
        if (!abort.signal.aborted) timer = setTimeout(refresh, 2_000);
      }
    }
    void refresh();
    return () => {
      abort.abort();
      clearTimeout(timer);
    };
  }, []);

  const job = status?.job;
  const active = job?.state === "queued" || job?.state === "running";
  const max = status?.latestCompletedDate;
  const first = from ?? max ?? "";
  const last = to ?? max ?? "";
  const canStart = Boolean(status?.inverters.length && max && first && last && first <= last && last <= max)
    && !active && !submitting;

  async function launch(apply: boolean) {
    if (!canStart) return;
    setSubmitting(true);
    setStartError(null);
    revision.current++;
    try {
      const job = await startArchive({ inverter: inverter || null, from: first, to: last, apply });
      revision.current++;
      setStatus((previous) => previous && { ...previous, job });
    } catch (error) {
      setStartError(String(error));
    } finally {
      setSubmitting(false);
    }
  }

  function windowLabel(window: ArchiveWindow) {
    return [window.inverter, t(archiveKinds[window.kind]), window.period].filter(Boolean).join(" · ");
  }

  const formatTimestamp = (seconds: number) =>
    new Intl.DateTimeFormat(locale, {
      dateStyle: "short", timeStyle: "short", timeZone: status?.timezone,
    }).format(new Date(seconds * 1000));

  return (
    <div className="flex flex-col gap-5">
      {readError && <p role="alert" className="text-sm text-destructive">{t("loadError", { error: readError })}</p>}
      {!status && !readError && <p className="text-sm text-muted-foreground">{t("loading")}</p>}
      {status && (
        <form className="flex flex-col gap-3" onSubmit={(event) => {
          event.preventDefault();
          void launch(false);
        }}>
          <div className="grid gap-3 sm:grid-cols-3">
            <div className="grid gap-1 text-sm">
              <label htmlFor="archive-inverter">{t("inverter")}</label>
              <select id="archive-inverter" className={control} value={inverter} disabled={active || submitting}
                onChange={(event) => setInverter(event.target.value)}>
                <option value="">{t("allInverters")}</option>
                {[...new Set(status.inverters)].map((name) => <option key={name}>{name}</option>)}
              </select>
            </div>
            <div className="grid gap-1 text-sm">
              <label htmlFor="archive-from">{t("archiveFrom")}</label>
              <input id="archive-from" className={control} type="date" required max={max} value={first}
                disabled={active || submitting} onChange={(event) => setFrom(event.target.value)} />
            </div>
            <div className="grid gap-1 text-sm">
              <label htmlFor="archive-to">{t("archiveTo")}</label>
              <input id="archive-to" className={control} type="date" required min={first} max={max} value={last}
                disabled={active || submitting} onChange={(event) => setTo(event.target.value)} />
            </div>
          </div>
          <p className="text-xs text-muted-foreground">{t("archiveDateZone", { timezone: status.timezone })}</p>
          <div className="flex flex-wrap gap-2">
            <Button type="submit" variant="outline" disabled={!canStart}>{t("archivePreview")}</Button>
            <Button type="button" disabled={!canStart} onClick={() => void launch(true)}>{t("archiveApply")}</Button>
          </div>
          {startError && <p role="alert" className="text-sm text-destructive">{t("loadError", { error: startError })}</p>}
        </form>
      )}
      {job && (
        <section className="space-y-3 border-t pt-4" aria-labelledby="archive-report">
          <h2 id="archive-report" className="text-sm font-semibold">{t("archiveReport")}</h2>
          <div className="text-sm">
            <p className="text-muted-foreground">
              {t(job.request.apply ? "archiveApplyMode" : "archivePreviewMode")} · {job.request.inverter || t("allInverters")} · {job.request.from} – {job.request.to}
              {job.startedAt !== null && <> · {formatTimestamp(job.startedAt)}</>}
              {job.finishedAt !== null && <> – {formatTimestamp(job.finishedAt)}</>}
            </p>
            <p role="status">{t(stateLabels[job.state])}{job.current && <> · {windowLabel(job.current)}</>}</p>
            {job.error && <p role="alert" className="text-destructive">{job.error}</p>}
          </div>
          {job.reports.length > 0 && (
            <div className="overflow-x-auto">
              <table className="w-full text-left text-sm">
                <thead className="text-muted-foreground">
                  <tr className="border-b">
                    <th scope="col" className="p-2">{t("archivePeriod")}</th>
                    <th scope="col" className="p-2">{t(job.request.apply ? "archiveInserted" : "archiveWouldInsert")}</th>
                    <th scope="col" className="p-2">{t("archiveMatched")}</th>
                    <th scope="col" className="p-2">{t("archiveConflicts")}</th>
                    <th scope="col" className="p-2">{t("archiveMissing")}</th>
                    <th scope="col" className="p-2">{t("status")}</th>
                  </tr>
                </thead>
                <tbody>
                  {job.reports.map((report, index) => (
                    <tr key={index} className="border-b align-top">
                      <th scope="row" className="p-2 font-normal">{windowLabel(report.window)}</th>
                      <td className="p-2 tabular-nums">{report.inserted}</td>
                      <td className="p-2 tabular-nums">{report.matched}</td>
                      <td className="p-2 tabular-nums">{report.conflicts}</td>
                      <td className="p-2 tabular-nums">{report.missing ?? "—"}</td>
                      <td className="p-2">{report.error ?? t(outcomeLabels[report.outcome])}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </section>
      )}
    </div>
  );
}
