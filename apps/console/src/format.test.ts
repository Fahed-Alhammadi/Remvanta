import { expect, it } from "vitest";
import { joinSender, splitSender } from "./format";

it.each([
  ["remvanta@example.com", "", "remvanta@example.com"],
  ["Remvanta <remvanta@example.com>", "Remvanta", "remvanta@example.com"],
  ["\"Home, Lab \\\"1\\\"\" <a@example.com>", "Home, Lab \"1\"", "a@example.com"],
  ["Zoë's <a@example.com>", "Zoë's", "a@example.com"],
  ["", "", ""],
])("takes the sender %s apart and puts it together again", (from, name, address) => {
  expect(splitSender(from)).toEqual({ name, address });
  expect(joinSender({ name, address })).toBe(from);
});
