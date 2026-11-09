import { describe, expect, it } from "vitest";
import { llmFormToInput, modelOptions } from "./LlmSettingsSection";

const base = {
  enabled: true,
  provider: "anthropic" as const,
  base_url: "",
  model: "claude-opus-5-5",
  api_key: "",
  remove_key: false,
  effort: "medium",
  max_input_chars: "60000",
  max_output_tokens: "16000",
  timeout_seconds: "300",
};

describe("llmFormToInput", () => {
  it("keeps the stored key when the field is empty", () => {
    const r = llmFormToInput(base);
    expect(typeof r).toBe("object");
    expect((r as { api_key: unknown }).api_key).toBeNull();
  });
  it("sets, and explicitly removes, the key", () => {
    expect((llmFormToInput({ ...base, api_key: " sk-1 " }) as { api_key: unknown }).api_key).toBe("sk-1");
    expect((llmFormToInput({ ...base, api_key: "x", remove_key: true }) as { api_key: unknown }).api_key).toBe("");
  });
  it("drops effort for OpenAI-compatible providers", () => {
    expect((llmFormToInput({ ...base, provider: "openai" }) as { effort: string }).effort).toBe("");
  });
  it("validates numbers, model and URL", () => {
    expect(llmFormToInput({ ...base, max_output_tokens: "10" })).toMatch(/Max output tokens/);
    expect(llmFormToInput({ ...base, model: " " })).toMatch(/Model/);
    expect(llmFormToInput({ ...base, base_url: "ftp://x" })).toMatch(/Base URL/);
  });
});

describe("modelOptions", () => {
  const models = [
    { id: "claude-opus-5-5", name: "Claude Opus 5.5" },
    { id: "llama3", name: "llama3" },
  ];
  it("labels models with display name and id", () => {
    expect(modelOptions(models, "claude-opus-5-5")).toEqual([
      { value: "claude-opus-5-5", label: "Claude Opus 5.5 (claude-opus-5-5)" },
      { value: "llama3", label: "llama3" },
    ]);
  });
  it("keeps the current model selectable if it is not listed", () => {
    expect(modelOptions(models, "my-finetune")[0]).toEqual({ value: "my-finetune", label: "my-finetune (not in list)" });
    expect(modelOptions(models, "").length).toBe(2);
  });
});
