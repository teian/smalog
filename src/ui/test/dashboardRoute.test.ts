import assert from "node:assert/strict";
import { test } from "node:test";
import { dashboardHref, readDashboardRoute } from "../src/lib/dashboardRoute.ts";

test("round-trips dashboard areas, tabs and inverter selection", () => {
  for (const path of [
    "/energy/day?inverter=2000233355&period=2026-12-15",
    "/energy/day?hide=power&hide=energy",
    "/energy/week?period=2026-12-14",
    "/energy/month?period=2026-12",
    "/energy/year?period=2026",
    "/events",
    "/device-statistics",
    "/grid-quality",
    "/system/transmissions?inverter=1100135759",
    "/system/application-log?level=warn&q=Bluetooth+WR1",
    "/system/archive-backfill",
    "/system/transmissions?inverter=123&outcome=failed&q=session.begin",
  ]) {
    const url = new URL(path, "http://localhost");
    assert.equal(dashboardHref(readDashboardRoute(url.pathname, url.search)), path);
  }
  assert.equal(readDashboardRoute("/system/application-log", "").systemTab, "log");
  assert.equal(readDashboardRoute("/system/archive-backfill", "?inverter=42&q=unused").serial, null);
  assert.equal(readDashboardRoute("/system/transmissions", "?outcome=bogus&level=warn").outcome, "");
  assert.equal(readDashboardRoute("/system/application-log", "?outcome=failed&level=warn").level, "warn");
  assert.equal(readDashboardRoute("/device-statistics/", "").section, "device");
});

test("falls back to the default view and ignores invalid parameters", () => {
  assert.equal(dashboardHref(readDashboardRoute("/", "")), "/energy/day");
  assert.equal(dashboardHref(readDashboardRoute("/unknown", "?inverter=4294967296")), "/energy/day");
  assert.equal(dashboardHref(readDashboardRoute("/energy/day", "?period=2026-02-30")), "/energy/day");
  assert.equal(dashboardHref(readDashboardRoute("/system/logs", "?inverter=-1&period=2026")), "/system/transmissions");
});
