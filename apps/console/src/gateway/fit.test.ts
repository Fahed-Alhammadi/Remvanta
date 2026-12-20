import { describe, expect, it } from "vitest";
import { fitScale, wantedSize } from "./fit";

describe("the size asked of the remote computer", () => {
  it("is the room there is, in whole pixels with an even width", () => {
    expect(wantedSize({ width: 1281.6, height: 700.4 })).toEqual({ width: 1280, height: 700 });
    expect(wantedSize({ width: 1001, height: 600 })).toEqual({ width: 1000, height: 600 });
  });
  it("stays within what a remote desktop accepts", () => {
    expect(wantedSize({ width: 120, height: 90 })).toEqual({ width: 640, height: 480 });
    expect(wantedSize({ width: 9000, height: 5000 })).toEqual({ width: 4096, height: 4096 });
    expect(wantedSize({ width: 0, height: 0 })).toEqual({ width: 640, height: 480 });
  });
});

describe("how much the remote picture is shrunk", () => {
  it("shows all of it", () => {
    expect(fitScale({ width: 1000, height: 500 }, { width: 2000, height: 500 })).toBe(0.5);
    expect(fitScale({ width: 1000, height: 250 }, { width: 1000, height: 500 })).toBe(0.5);
  });
  it("never enlarges it", () => {
    expect(fitScale({ width: 3000, height: 2000 }, { width: 1024, height: 768 })).toBe(1);
  });
  it("leaves a picture that is not there yet alone", () => {
    expect(fitScale({ width: 1000, height: 500 }, { width: 0, height: 0 })).toBe(1);
    expect(fitScale({ width: 0, height: 0 }, { width: 1024, height: 768 })).toBe(1);
  });
});
