import { expect, it } from "vitest";
import { crumbs } from "./crumbs";

const paths = (path: string) => crumbs(path).map((c) => `${c.label} ${c.path}`);

it("gives each folder of a path, and what opens it", () => {
  expect(paths("/home/me/a b")).toEqual(["/ /", "home /home", "me /home/me", "a b /home/me/a b"]);
  expect(paths("/")).toEqual(["/ /"]);
  expect(paths("C:\\Users\\me")).toEqual(["C: C:\\", "Users C:\\Users", "me C:\\Users\\me"]);
  expect(paths("D:\\")).toEqual(["D: D:\\"]);
});

it("does not split a name on a Mac or Linux at a backslash", () => {
  expect(paths("/home/a\\b/c")).toEqual(["/ /", "home /home", "a\\b /home/a\\b", "c /home/a\\b/c"]);
});

it("keeps the two names of a shared folder together", () => {
  expect(paths("\\\\nas\\films\\2026")).toEqual(["\\\\nas\\films \\\\nas\\films", "2026 \\\\nas\\films\\2026"]);
});
