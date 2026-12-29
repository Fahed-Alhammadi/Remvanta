# Getting help

Remvanta is made by one person. A question with the right details gets a good answer much sooner.

## Look here first

| What you see | Try this |
| --- | --- |
| The page says that this browser cannot connect | Open it by `https://` or on `localhost`. [How to set up HTTPS](docs/guides/https.md) |
| A computer shows as offline | The app must be running and somebody signed in there. A Windows or Linux PC can run [the service](docs/guides/sign-in-screen.md) instead |
| The app waits, and nothing shows up on the web page | Check the address in the app, and that **Allow new computers to ask** is on in the server's Settings. A request ends after 15 minutes |
| The app says that the server is too old | Update the server first. A new app needs a server from 0.11.0 to be added |
| Nobody answers at the other computer | Open **Ready to be reached** above the list of devices: it says what that computer lacks. [More about it](docs/guides/computers.md#ready-to-be-reached) |
| No files, or no sound, on any computer | Choose **Allow full control of your computers** on the page Ready to be reached. Servers from before 0.11.0 need it once |
| "The connection could not be made" (under Sessions: "Negotiation timeout") | Update the app on that computer to 0.14.0 or newer, and check that your proxy passes WebSockets on, also for `/ws/v1/tunnel`. [When a session fails](docs/guides/when-a-session-fails.md) |
| You lost the owner's password | [Make a link for a new one](docs/guides/updating-and-backup.md#if-you-lost-the-password) |
| You are asked for two-step sign-in, or refused without it | It is needed to connect with nobody there. Set it up under Account |
| The session opens and ends at once | Look at the reason on the web page under Sessions, then at the log of the computer you wanted to reach. [When a session fails](docs/guides/when-a-session-fails.md) |
| The Mac's screen is not shown, or the mouse does nothing | Allow Screen Recording and Accessibility on that Mac. The app's window has a button for the one that is missing |
| Linux: "No suitable fusermount binary found" | The AppImage needs the package `fuse3` to open itself. [How to install it](docs/guides/computers.md#on-a-small-linux-system) |
| Linux: the computer cannot be shared | Only X11 screens can be controlled, not Wayland. [What to change](docs/guides/sign-in-screen.md#a-linux-pc-at-its-sign-in-screen) |
| Windows warns about the installer | It is not code signed. Choose "More info", then "Run anyway" |
| The server does not start after an update | `docker logs remvanta` says why. [Updating](docs/guides/updating-and-backup.md) |

The [documentation](docs/README.md) has the rest.

## Ask

- **A question or a problem:** [open an issue](https://github.com/Fahed-Alhammadi/Remvanta/issues/new/choose). Look through the
  [existing ones](https://github.com/Fahed-Alhammadi/Remvanta/issues?q=is%3Aissue) first, also the closed ones.
- **A security problem:** [report it privately](https://github.com/Fahed-Alhammadi/Remvanta/security/advisories/new).

Please leave out passwords, recovery codes, links that reset a password, tokens and personal data.

Only the [latest release](https://github.com/Fahed-Alhammadi/Remvanta/releases/latest) is supported. If yours is older, update first:
the problem may be gone.
