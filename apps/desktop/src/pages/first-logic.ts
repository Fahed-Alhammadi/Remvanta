/**
 * What the first page sends for the address a person typed: this computer asks that server to
 * add it. Where the system service makes this PC reachable, the app only chooses the server.
 */
export function firstCommand(text: string, unattended: boolean, service: boolean): { cmd: string; [key: string]: unknown } | null {
  const server = text.trim();
  if (!server) return null;
  return service ? { cmd: "set_server", url: server } : { cmd: "ask_to_join", server, name: "", unattended };
}

export interface FirstTexts { title: string; lead: string; label: string; placeholder: string; switchShown: boolean }

/**
 * What the first page says. Where the system service already makes this PC reachable
 * (`service`), the app adds nothing: it only needs the server, to use other computers.
 */
export function firstTexts(service: boolean, thisComputer: string): FirstTexts {
  const label = "Your server's address";
  const placeholder = "https://remote.example.com";
  if (service) {
    return {
      title: `Use other computers from ${thisComputer}`,
      lead: `People you allowed already reach ${thisComputer} through the Remvanta service, which was set up when Remvanta was installed. To use other computers from here, type your server's address.`,
      label, placeholder, switchShown: false,
    };
  }
  return {
    title: `Add ${thisComputer} to Remvanta`,
    lead: "Type the address of your server. Then accept this computer on the server's web page.",
    label, placeholder, switchShown: true,
  };
}
