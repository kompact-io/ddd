import { expect, test } from "vitest";
import { eventsJsonl } from "./events.js";

test("Events export follows storage order, even if the clock moves backwards", () => {
  const time = 1760000000000;
  expect(eventsJsonl([
    { code: "started", time },
    { code: "published", time: time - 1 },
    { code: "bad", time: time - 1 },
  ])).toBe(
    '{"time":1760000000000,"code":"started"}\n' +
    '{"time":1759999999999,"code":"published"}\n' +
    '{"time":1759999999999,"code":"bad"}\n',
  );
  expect(eventsJsonl([])).toBe("");
});

test("Events export discards malformed records and never copies extra fields", () => {
  const time = 1760000000000;
  const secret = "ddd:v1:read:secret";
  expect(eventsJsonl([
    { time, code: "joined", message: "private", share: secret, server: "https://example.test", key: "private", error: "raw error" },
    { time, code: secret },
    { time, code: "toString" },
    { time, code: ["joined"] },
    { time: secret, code: "joined" },
    { time: Infinity, code: "joined" },
    { time: 1.5, code: "joined" },
    { time: Number.MAX_SAFE_INTEGER, code: "joined" },
    Object.create({ time, code: "joined" }),
    null,
  ])).toBe('{"time":1760000000000,"code":"joined"}\n');
  expect(eventsJsonl({ time, code: "joined" })).toBe("");
});
