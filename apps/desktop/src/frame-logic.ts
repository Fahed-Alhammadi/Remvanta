// Which pages the main window offers.
export type PageName = "devices" | "this" | "settings";

/**
 * The pages in the order of the bar. The other computers appear once this one is added.
 * Settings is always there: a copy that is not added yet still updates itself and has its
 * About page.
 */
export function pagesFor(enrolled: boolean): PageName[] {
  return enrolled ? ["devices", "this", "settings"] : ["this", "settings"];
}
