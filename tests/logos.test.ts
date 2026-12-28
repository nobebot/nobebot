import assert from "node:assert/strict";
import { test } from "node:test";

import { logoOf } from "../src/panel/logos.ts";

test("finds the logo by the name of the model, not by who offers it", () => {
  for (const [id, name, expected] of [
    ["anthropic/claude-opus-5-6", "Claude Opus 5.6", "claude"],
    ["gpt-6-luna", "GPT-6 Luna", "openai"],
    ["openai/gpt-6", "GPT-6", "openai"],
    ["openrouter/openai/o7", "o7", "openai"],
    ["gemini-helium", "Gemini Helium", "gemini"],
    ["opencode/deepseek-v4.1-flash-free", "DeepSeek V4.1", "deepseek"],
    ["opencode/hy4-flash-free", "Hy4 flash Free", "hunyuan"],
    ["opencode/mimo-v2.6-flash-free", "MiMo-V2.6", undefined],
    ["opencode/nemotron-3.5-lightning-free", "Nemotron 3.5", "nvidia"],
    ["openai/other", "Other", undefined],
    ["opencode/big-pickle", "Big Pickle", undefined],
  ] as const) {
    assert.equal(logoOf({ id, name }), expected, id);
  }
});
