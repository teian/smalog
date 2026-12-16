import type { LogLevel, Range, TransmissionOutcome } from "./api";
import type { DashboardSection } from "../components/DashboardNavigation";
import type { SystemTab } from "../components/SystemView";

export const RANGES: readonly Range[] = ["day", "week", "month", "year"];
export const SYSTEM_TABS: readonly SystemTab[] = ["transmissions", "log", "archive"];
export const OUTCOMES: readonly TransmissionOutcome[] = ["ok", "empty", "unsupported", "failed"];
export const LOG_LEVELS: readonly LogLevel[] = ["error", "warn", "info", "debug", "trace"];

const SECTION_PATHS: Record<DashboardSection, string> = {
  energy: "energy",
  events: "events",
  device: "device-statistics",
  grid: "grid-quality",
  system: "system",
};

const SYSTEM_PATHS: Record<SystemTab, string> = {
  transmissions: "transmissions",
  log: "application-log",
  archive: "archive-backfill",
};

export interface DashboardRoute {
  section: DashboardSection;
  range: Range;
  systemTab: SystemTab;
  serial: number | null;
  period: string | null;
  hiddenSeries: string[];
  outcome: TransmissionOutcome | "";
  level: LogLevel | "";
  search: string;
}

function readPeriod(range: Range, value: string | null): string | null {
  if (!value) return null;
  if (range === "year") return /^\d{4}$/.test(value) && Number(value) > 0 ? value : null;
  if (range === "month") {
    return /^\d{4}-(0[1-9]|1[0-2])$/.test(value) && !value.startsWith("0000") ? value : null;
  }
  if (!/^\d{4}-\d{2}-\d{2}$/.test(value) || value.startsWith("0000")) return null;
  const date = new Date(`${value}T00:00:00Z`);
  if (!Number.isFinite(date.getTime()) || date.toISOString().slice(0, 10) !== value) return null;
  return value;
}

export function readDashboardRoute(pathname: string, query: string): DashboardRoute {
  const [area, view] = pathname.replace(/^\/|\/$/g, "").split("/");
  const section = (Object.keys(SECTION_PATHS) as DashboardSection[])
    .find((section) => SECTION_PATHS[section] === area) ?? "energy";
  const range = section === "energy" ? RANGES.find((range) => range === view) ?? "day" : "day";
  const systemTab = section === "system"
    ? SYSTEM_TABS.find((tab) => SYSTEM_PATHS[tab] === view) ?? "transmissions"
    : "transmissions";
  const params = new URLSearchParams(query);
  const inverter = params.get("inverter");
  const serial = !(section === "system" && systemTab === "archive") && inverter != null && /^\d+$/.test(inverter) && Number(inverter) <= 0xffff_ffff
    ? Number(inverter)
    : null;
  const period = section === "energy" ? readPeriod(range, params.get("period")) : null;
  const isSystem = section === "system";
  const outcome = isSystem && systemTab === "transmissions"
    ? OUTCOMES.find((value) => value === params.get("outcome")) ?? ""
    : "";
  const level = isSystem && systemTab === "log"
    ? LOG_LEVELS.find((value) => value === params.get("level")) ?? ""
    : "";
  const search = isSystem && systemTab !== "archive" ? params.get("q") ?? "" : "";
  const hiddenSeries = section === "energy" && range === "day"
    ? [...new Set(params.getAll("hide").filter(Boolean))]
    : [];
  return { section, range, systemTab, serial, period, hiddenSeries, outcome, level, search };
}

export function dashboardHref(route: DashboardRoute): string {
  let path = `/${SECTION_PATHS[route.section]}`;
  if (route.section === "energy") path += `/${route.range}`;
  if (route.section === "system") path += `/${SYSTEM_PATHS[route.systemTab]}`;
  const params = new URLSearchParams();
  if (route.serial !== null && !(route.section === "system" && route.systemTab === "archive")) params.set("inverter", String(route.serial));
  if (route.section === "energy" && route.period) params.set("period", route.period);
  if (route.section === "energy" && route.range === "day") {
    for (const key of route.hiddenSeries) params.append("hide", key);
  }
  if (route.section === "system") {
    if (route.systemTab === "log" && route.level) params.set("level", route.level);
    if (route.systemTab === "transmissions" && route.outcome) params.set("outcome", route.outcome);
    if (route.systemTab !== "archive" && route.search) params.set("q", route.search);
  }
  return params.size > 0 ? `${path}?${params}` : path;
}
