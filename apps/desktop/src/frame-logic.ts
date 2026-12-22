// Which pages the main window offers.
import type { Direct } from "./core";

export type PageName = "devices" | "this" | "settings";

/**
 * The pages in the order of the bar. The other computers appear once this one is added, or
 * for someone who uses Remvanta without a server. Settings is always there: a copy that is
 * not added yet still updates itself and has its About page.
 */
export function pagesFor(enrolled: boolean, withoutServer: boolean): PageName[] {
  return enrolled || withoutServer ? ["devices", "this", "settings"] : ["this", "settings"];
}

/** Whether this computer is, or was, used without a server. */
export function usedDirectly(direct: (Pick<Direct, "enabled"> & { saved: unknown[] }) | null): boolean {
  return !!direct && (direct.enabled || direct.saved.length > 0);
}
