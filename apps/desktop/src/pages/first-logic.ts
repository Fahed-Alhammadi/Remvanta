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

export interface FirstTexts { title: string; lead: string; label: string; placeholder: string; hint: string; switchShown: boolean }

/**
 * What the first page says. Where the system service already makes this PC reachable
 * (`service`), the app adds nothing: it only needs the server, to use other computers.
 */
export function firstTexts(service: boolean, thisComputer: string): FirstTexts {
  if (service) {
    return {
      title: `Use other computers from ${thisComputer}`,
      lead: `People you allowed already reach ${thisComputer} through the Remvanta service, which was set up when Remvanta was installed. To use other computers from here, type your server's address.`,
      label: "Your server's address",
      placeholder: "https://remote.example.com",
      hint: "",
      switchShown: false,
    };
  }
  return {
    title: `Add ${thisComputer} to Remvanta`,
    lead: "In your Remvanta console choose Add device, press Show the line, copy the line and paste it here.",
    label: "Line from the console",
    placeholder: "https://remote.example.com#ABCD-EFGH-2345-QRST-UVWX",
    hint: "You can change this later under This computer. To only use other computers from here, type just the server's address.",
    switchShown: true,
  };
}
