import { describe, expect, it } from "vitest";
import { planes } from "./draw";

const packed = (width: number, height: number, body: number[]) => {
  const bytes = new Uint8Array(8 + body.length);
  new DataView(bytes.buffer).setUint32(0, width, true);
  new DataView(bytes.buffer).setUint32(4, height, true);
  bytes.set(body, 8);
  return bytes;
};

describe("a packed picture", () => {
  it("splits into its three planes", () => {
    const picture = planes(packed(4, 2, [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]));
    expect(picture).toMatchObject({ width: 4, height: 2, halfWidth: 2, halfHeight: 1 });
    expect([...picture!.y]).toEqual([1, 2, 3, 4, 5, 6, 7, 8]);
    expect([...picture!.u]).toEqual([9, 10]);
    expect([...picture!.v]).toEqual([11, 12]);
  });

  it("rounds the colour planes up for an odd size", () => {
    const picture = planes(packed(3, 3, [...Array(9).fill(1), ...Array(4).fill(2), ...Array(4).fill(3)]));
    expect(picture).toMatchObject({ halfWidth: 2, halfHeight: 2 });
    expect([...picture!.v]).toEqual([3, 3, 3, 3]);
  });

  it("is refused when it is too short, empty, or has no size", () => {
    expect(planes(packed(4, 2, [1, 2, 3]))).toBeNull();
    expect(planes(new Uint8Array(3))).toBeNull();
    expect(planes(packed(0, 0, []))).toBeNull();
  });
});
