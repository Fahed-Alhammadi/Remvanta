import { describe, expect, it } from "vitest";
import { GET_CLIPBOARD, MAX_CLIPBOARD_BYTES, clipboardAnswer, setClipboard } from "./clipboard";

describe("the clipboard channel", () => {
  it("asks for the computer's text", () => {
    expect(JSON.parse(GET_CLIPBOARD)).toEqual({ t: "get" });
  });

  it("sends text, counted in bytes", () => {
    expect(JSON.parse(setClipboard('café "quoted"\nline two') ?? "null")).toEqual({ t: "set", text: 'café "quoted"\nline two' });
    expect(setClipboard("a".repeat(MAX_CLIPBOARD_BYTES))).not.toBeNull();
    expect(setClipboard("a".repeat(MAX_CLIPBOARD_BYTES + 1))).toBeNull();
    // Two bytes each: half as many characters already fill it.
    expect(setClipboard("é".repeat(MAX_CLIPBOARD_BYTES / 2 + 1))).toBeNull();
    expect(setClipboard("")).toBeNull();
  });

  it("reads the computer's three answers", () => {
    expect(clipboardAnswer('{"t":"ok","bytes":12}')).toEqual({ t: "ok", bytes: 12 });
    expect(clipboardAnswer('{"t":"text","text":"hello"}')).toEqual({ t: "text", text: "hello" });
    expect(clipboardAnswer('{"t":"error","code":"too_large"}')).toEqual({ t: "error", code: "too_large" });
  });

  it("drops anything else", () => {
    for (const bad of ["", "nonsense", "[]", "null", '{"t":"text"}', '{"t":"text","text":7}', '{"t":"ok","bytes":-1}', '{"t":"ok","bytes":1.5}',
      '{"t":"error","code":"<b>"}', '{"t":"run","text":"x"}', '{"t":"text","text":"x","more":1}']) {
      expect(clipboardAnswer(bad), bad).toBeNull();
    }
    expect(clipboardAnswer(JSON.stringify({ t: "text", text: "a".repeat(MAX_CLIPBOARD_BYTES + 1) }))).toBeNull();
    expect(clipboardAnswer("x".repeat(200_001))).toBeNull();
  });
});
