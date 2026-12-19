// @vitest-environment jsdom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it } from "vitest";
import { usePaged } from "./hooks";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

type Row = { id: string };
type Answer = { items: Row[]; next_cursor?: string };

it("drops a late answer to Load more that was asked under another filter", async () => {
  // The second page of filter A answers only when the test lets it.
  let release: (answer: Answer) => void = () => {};
  const load = (filter: string, cursor: string | undefined): Promise<Answer> => {
    if (cursor === undefined) return Promise.resolve({ items: [{ id: filter + "1" }], next_cursor: filter + "-next" });
    if (filter === "A") return new Promise((resolve) => { release = resolve; });
    return Promise.resolve({ items: [{ id: filter + "2" }] });
  };

  let list!: ReturnType<typeof usePaged<Row>>;
  function Probe({ filter }: { filter: string }) {
    list = usePaged<Row>((cursor) => load(filter, cursor), [filter]);
    return null;
  }
  const ids = () => (list.items ?? []).map((row) => row.id);

  const root = createRoot(document.createElement("div"));
  await act(async () => root.render(<Probe filter="A" />));
  expect(ids()).toEqual(["A1"]);

  await act(async () => { void list.more(); });
  expect(list.moreBusy).toBe(true);

  await act(async () => root.render(<Probe filter="B" />));
  expect(ids()).toEqual(["B1"]);
  expect(list.moreBusy).toBe(false);

  await act(async () => release({ items: [{ id: "A2" }] }));
  expect(ids()).toEqual(["B1"]);

  // The new filter's own next page still loads.
  await act(async () => { await list.more(); });
  expect(ids()).toEqual(["B1", "B2"]);
  await act(async () => root.unmount());
});
