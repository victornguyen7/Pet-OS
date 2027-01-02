// npm test. Plain JavaScript, so that it needs no types for Node.
import assert from "node:assert/strict";
import { test } from "node:test";
import { axis } from "./timeline.ts";

process.env.TZ = "America/New_York";
const at = (text) => new Date(text).getTime() / 1000;
const day = (...times) => axis(times.map(([start, end]) => ({ start: at(start), end: at(end), mode: "study" })));
const clock = (secs) => new Date(secs * 1000).toLocaleString("sv-SE").slice(5, 16);

test("one minute is an hour wide", () => {
  const { from, to, hours } = day(["2027-01-04T09:05", "2027-01-04T09:06"]);
  assert.deepEqual([from, to, ...hours].map(clock), ["01-04 09:00", "01-04 10:00", "01-04 09:00", "01-04 10:00"]);
});

test("a full day, and one that goes past midnight", () => {
  const full = day(["2027-01-04T00:00", "2027-01-05T00:00"]);
  assert.deepEqual([(full.to - full.from) / 3600, full.hours.length], [24, 7]);
  const late = day(["2027-01-04T21:30", "2027-01-04T22:00"], ["2027-01-04T23:50", "2027-01-05T00:30"]);
  assert.deepEqual(late.hours.map(clock), ["01-04 21:00", "01-04 22:00", "01-04 23:00", "01-05 00:00", "01-05 01:00"]);
});

test("the clocks change", () => {
  const hours = (date) => {
    const { from, to } = day([`${date}T00:00`, `${date}T23:59`]);
    return (to - from) / 3600;
  };
  assert.deepEqual(["2027-03-14", "2027-11-07"].map(hours), [23, 25]);
});
