import { describe, expect, it } from "vitest";
import { ASK_DISPLAYS, chooseDisplay, displayLabel, parseDisplays } from "./displays";

describe("the host's list of screens", () => {
  it("asks and chooses in the contract's words", () => {
    expect(ASK_DISPLAYS).toBe('{"t":"displays"}');
    expect(chooseDisplay("229")).toBe('{"t":"display","id":"229"}');
  });

  it("reads a list", () => {
    const list = parseDisplays('{"t":"displays","displays":[{"id":"228","name":"DUMMY0"},{"id":"229","name":""}],"current":"229"}');
    expect(list).toEqual({ displays: [{ id: "228", name: "DUMMY0" }, { id: "229", name: "" }], current: "229" });
    expect(list?.displays.map((d, i) => displayLabel(d, i + 1))).toEqual(["Screen 1 (DUMMY0)", "Screen 2"]);
    expect(parseDisplays('{"t":"displays","displays":[],"current":""}')).toEqual({ displays: [], current: "" });
  });

  it("refuses what an honest host does not send", () => {
    const bad = [
      "not json",
      '{"t":"move","x":0,"y":0}',
      '{"t":"displays","displays":[{"id":"1","name":""}],"current":"2"}',
      '{"t":"displays","displays":[{"id":"one","name":""}],"current":"one"}',
      '{"t":"displays","displays":[{"id":"1","name":"a\\nb"}],"current":"1"}',
      '{"t":"displays","displays":[{"id":"1","name":"","more":1}],"current":"1"}',
      '{"t":"displays","displays":[{"id":"1","name":""}],"current":"1","more":1}',
      `{"t":"displays","displays":[{"id":"1","name":"${"n".repeat(65)}"}],"current":"1"}`,
      `{"t":"displays","displays":[${Array.from({ length: 17 }, (_, n) => `{"id":"${n}","name":""}`).join(",")}],"current":"0"}`,
    ];
    for (const text of bad) expect(parseDisplays(text), text).toBeNull();
  });
});
