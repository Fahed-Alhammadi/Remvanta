/**
 * What the first page sends for the text a person typed. The console's line (an address,
 * a `#` and a code) adds this computer in one step; an address alone only chooses the
 * server, for someone who wants to use other computers from here.
 */
export function firstCommand(text: string, unattended: boolean): { cmd: string; [key: string]: unknown } | null {
  const line = text.trim();
  if (!line) return null;
  if (line.includes("#")) return { cmd: "join", line, name: "", unattended };
  return { cmd: "set_server", url: line };
}
