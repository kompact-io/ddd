import { fileURLToPath } from "node:url";
import { expect, test } from "vitest";
import { gitRef } from "../build-info.js";
import pkg from "../package.json";

test("the compiled build metadata uses the app version and resolved Git revision", () => {
  expect(__DDD_BUILD__).toEqual({
    version: pkg.version,
    ref: gitRef(process.env.DDD_GIT_REF),
  });
});

test("only full Git revisions or unknown become build metadata", () => {
  const full = "a".repeat(40);
  expect(gitRef(full)).toBe(full);
  expect(gitRef(`${full}-dirty`)).toBe(`${full}-dirty`);
  expect(gitRef("b".repeat(64))).toBe("b".repeat(64));
  expect(gitRef("main")).toBe("unknown");
  expect(gitRef(`${full}\nnot-a-ref`)).toBe("unknown");
  expect(gitRef(undefined, fileURLToPath(new URL(".", import.meta.url)))).toBe("unknown");
});
