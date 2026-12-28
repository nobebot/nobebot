import assert from "node:assert/strict";
import { test } from "node:test";
import { testRun } from "../src/test-command.ts";
// The app checks its own version of the classifier against the same commands.
import commands from "./test-commands.json" with { type: "json" };

test("recognizes test runs", () => {
  for (const command of commands.conclusive) {
    assert.equal(testRun(command), "conclusive", command);
  }
});

test("knows when the exit code is not the one of the tests", () => {
  for (const command of commands.inconclusive) {
    assert.equal(testRun(command), "inconclusive", command);
  }
});

test("ignores everything else", () => {
  for (const command of commands.other) {
    assert.equal(testRun(command), undefined, command);
  }
});
