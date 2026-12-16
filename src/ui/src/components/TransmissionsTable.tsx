import { useMemo } from "react";
import { OUTCOMES } from "@/lib/dashboardRoute";
import type { Transmission, TransmissionOutcome } from "@/lib/api";
import { useI18n } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import { Badge } from "@/components/ui/badge";
import { ChevronRight } from "lucide-react";
import {
  formatTimestamp,
  LoadOlder,
  PauseButton,
  RingStatus,
  type RingView,
} from "@/components/SystemView";


/** The label key for one outcome. */
const outcomeLabel = (outcome: TransmissionOutcome) =>
  outcome === "ok"
    ? "outcomeOk"
    : outcome === "empty"
      ? "outcomeEmpty"
      : outcome === "unsupported"
        ? "outcomeUnsupported"
        : "outcomeFailed";

/** SMA command and LRI window, rendered the way SBFspot and the SMA
 *  documentation write them, so a value can be compared against either. */
function hex(value: number | null, digits: number): string {
  if (value == null) return "—";
  return `0x${value.toString(16).toUpperCase().padStart(digits, "0")}`;
}

export function TransmissionsTable({
  view,
  outcome,
  onOutcomeChange,
  search,
  onSearchChange,
  paused,
  onTogglePause,
}: {
  view: RingView<Transmission>;
  outcome: TransmissionOutcome | "";
  onOutcomeChange: (value: TransmissionOutcome | "") => void;
  search: string;
  onSearchChange: (search: string) => void;
  paused: boolean;
  onTogglePause: () => void;
}) {
  const { t, language } = useI18n();

  const rows = useMemo(() => {
    const needle = search.trim().toLowerCase();
    if (!needle) return view.state.entries;
    return view.state.entries.filter(
      (entry) =>
        entry.target.toLowerCase().includes(needle) ||
        entry.requestKind.toLowerCase().includes(needle) ||
        (entry.error?.toLowerCase().includes(needle) ?? false),
    );
  }, [view.state.entries, search]);

  const rounds = useMemo(() => {
    const groups = new Map<string, { startedAt: number; entries: Transmission[] }>();
    for (const entry of rows) {
      const startedAt = entry.roundStartedAt ?? entry.occurredAt;
      const key = entry.roundStartedAt == null
        ? `entry-${entry.sequence}`
        : `${entry.roundEstimated ? "legacy" : "poll"}-${startedAt}`;
      const round = groups.get(key);
      if (round) round.entries.push(entry);
      else groups.set(key, { startedAt, entries: [entry] });
    }
    return [...groups].sort(([, a], [, b]) => b.startedAt - a.startedAt);
  }, [rows]);

  const window = view.state.window;
  const disabled = window != null && window.retentionHours === 0;

  return (
    <div className="flex min-w-0 flex-col gap-3">
      <div className="flex flex-wrap items-center gap-2">
        <label className="sr-only" htmlFor="transmission-outcome">
          {t("colOutcome")}
        </label>
        <select
          id="transmission-outcome"
          className="min-h-9 rounded-md border bg-background px-2 py-1 text-sm"
          value={outcome}
          onChange={(event) =>
            onOutcomeChange(event.target.value as TransmissionOutcome | "")
          }
        >
          <option value="">{t("allOutcomes")}</option>
          {OUTCOMES.map((value) => (
            <option key={value} value={value}>
              {t(outcomeLabel(value))}
            </option>
          ))}
        </select>
        <label className="sr-only" htmlFor="transmission-search">
          {t("filterPlaceholder")}
        </label>
        <input
          id="transmission-search"
          type="search"
          className="min-h-9 w-full rounded-md border bg-background px-2 py-1 text-sm sm:w-56"
          placeholder={t("filterPlaceholder")}
          value={search}
          onChange={(event) => onSearchChange(event.target.value)}
        />
        <PauseButton paused={paused} onToggle={onTogglePause} />
      </div>

      <RingStatus window={window} paused={paused} failed={view.failed} />

      {disabled ? (
        <p className="py-6 text-center text-sm text-muted-foreground">
          {t("transmissionsDisabled")}
        </p>
      ) : rows.length === 0 ? (
        <p className="py-6 text-center text-sm text-muted-foreground">
          {t("ringEmpty")}
        </p>
      ) : (
        <>
          <div className="min-w-0 divide-y overflow-hidden rounded-md border">
            {rounds.map(([key, { startedAt, entries }]) => {
              const targets = [...new Set(entries.map((entry) => entry.target))];
              const failed = entries.filter((entry) => entry.outcome === "failed").length;
              return (
                <details key={key} className="group min-w-0">
                  <summary className={cn(
                    "flex min-w-0 cursor-pointer list-none items-start gap-2 px-3 py-2 text-sm hover:bg-muted/50 focus-visible:outline focus-visible:outline-offset-[-2px] [&::-webkit-details-marker]:hidden",
                    failed > 0 && "bg-destructive/10",
                  )}>
                    <ChevronRight className="mt-0.5 size-4 shrink-0 group-open:rotate-90" aria-hidden />
                    <div className="flex min-w-0 flex-1 flex-wrap items-baseline gap-x-3 gap-y-1">
                      <span className="tabular-nums">{formatTimestamp(startedAt, language)}</span>
                      <span className="min-w-0 [overflow-wrap:anywhere]">
                        {targets.length === 1 ? targets[0] : t("pollTargets", { count: targets.length })}
                      </span>
                      <span className="text-xs text-muted-foreground">
                        {t("pollExchanges", { count: entries.length })}
                      </span>
                      {failed > 0 && (
                        <Badge variant="destructive">{t("pollFailures", { count: failed })}</Badge>
                      )}
                    </div>
                  </summary>
                  <ul className="min-w-0 divide-y border-t bg-background/50">
                    {[...entries].reverse().map((entry) => (
                      <li key={entry.sequence} className="min-w-0 space-y-2 px-3 py-2 text-sm [overflow-wrap:anywhere]">
                        <div className="flex min-w-0 flex-wrap items-baseline gap-x-3 gap-y-1">
                          <span className="text-xs tabular-nums text-muted-foreground">
                            {formatTimestamp(entry.occurredAt, language)}
                          </span>
                          <span className="min-w-0 font-mono text-xs font-medium">{entry.requestKind}</span>
                          <Badge variant={entry.outcome === "failed" ? "destructive" : "outline"}>
                            {t(outcomeLabel(entry.outcome))}
                          </Badge>
                        </div>
                        <dl className="grid min-w-0 grid-cols-2 gap-x-3 gap-y-1 text-xs sm:grid-cols-3">
                          <div className="col-span-2 min-w-0 sm:col-span-3">
                            <dt className="text-muted-foreground">{t("colTarget")}</dt>
                            <dd>{entry.target}</dd>
                          </div>
                          <div className="min-w-0">
                            <dt className="text-muted-foreground">{t("colTransport")}</dt>
                            <dd>{entry.transport}</dd>
                          </div>
                          <div className="min-w-0">
                            <dt className="text-muted-foreground">{t("colCommand")}</dt>
                            <dd className="font-mono">{hex(entry.command, 8)}</dd>
                          </div>
                          <div className="min-w-0">
                            <dt className="text-muted-foreground">{t("colRegisters")}</dt>
                            <dd className="font-mono">
                              {entry.firstLri == null ? "—" : `${hex(entry.firstLri, 8)}–${hex(entry.lastLri, 8)}`}
                            </dd>
                          </div>
                          <div className="min-w-0">
                            <dt className="text-muted-foreground">{t("colDuration")}</dt>
                            <dd className="tabular-nums">{entry.durationMs} ms</dd>
                          </div>
                          <div className="min-w-0">
                            <dt className="text-muted-foreground">{t("colFrames")}</dt>
                            <dd className="tabular-nums">
                              {entry.totalFrames}
                              {entry.devices.length > 0 && (
                                <> ({t("devicesAnswered", {
                                  answered: entry.devices.filter((device) => device.frames > 0).length,
                                  addressed: entry.devices.length,
                                })})</>
                              )}
                            </dd>
                          </div>
                        </dl>
                        {entry.readings?.length ? (
                          <div className="space-y-1">
                            <p className="text-xs font-medium text-muted-foreground">{t("transmissionReadings")}</p>
                            <ul className="space-y-0.5 font-mono text-xs">
                              {entry.readings.map((reading, index) => <li key={index}>{reading}</li>)}
                            </ul>
                          </div>
                        ) : entry.totalFrames > 0 && (
                          <p className="text-xs text-muted-foreground">{t("transmissionReadingsMissing")}</p>
                        )}
                        {entry.error && <p className="text-xs text-destructive">{entry.error}</p>}
                        {entry.detail && <p className="text-xs text-muted-foreground">{entry.detail}</p>}
                      </li>
                    ))}
                  </ul>
                </details>
              );
            })}
          </div>
          <LoadOlder
            atOldest={view.state.atOldest}
            loading={view.loadingOlder}
            onLoad={view.loadOlder}
          />
        </>
      )}
    </div>
  );
}
