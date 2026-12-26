# Getting help

Remvanta is made by one person. A question with the right details gets a good answer much sooner.

## Look here first

| What you see | Try this |
| --- | --- |
| The console says that this browser cannot connect to a computer with the app | Open the console by `https://` or on `localhost`. [How to set up HTTPS](docs/guides/https.md) |
| A computer shows as offline | The app must be running and somebody signed in there. A Windows or Linux PC can run [the service](docs/guides/sign-in-screen.md) instead |
| Nobody answers at the other computer | Allow unattended access in its group's policy, and turn on the switch on that computer. [Adding your computers](docs/guides/computers.md) |
| You are asked for two-step sign-in, or refused without it | It is needed to connect with nobody there. Set it up under Account |
| The session opens and ends at once | Look at the reason in the console under Sessions, then at the log of the computer you wanted to reach. [When a session fails](docs/guides/when-a-session-fails.md) |
| The Mac's screen is not shown, or the mouse does nothing | Allow Screen Recording and Accessibility on that Mac. The app's window has a button for the one that is missing |
| Direct connections: too many wrong passwords | That address has to wait 15 minutes. A computer that is already known still gets in |
| Linux: "No suitable fusermount binary found" | The AppImage needs the package `fuse3` to open itself. [How to install it](docs/guides/computers.md#on-a-small-linux-system) |
| Linux: the computer cannot be shared | Only X11 screens can be controlled, not Wayland. [What to change](docs/guides/sign-in-screen.md#a-linux-pc-at-its-sign-in-screen) |
| Windows warns about the installer | It is not code signed. Choose "More info", then "Run anyway" |
| The server does not start after an update | `docker logs remvanta` says why. [Updating](docs/guides/updating-and-backup.md) |

The [documentation](docs/README.md) has the rest.

## Ask

- **A question or a problem:** [open an issue](https://github.com/Fahed-Alhammadi/Remvanta/issues/new/choose). Look through the
  [existing ones](https://github.com/Fahed-Alhammadi/Remvanta/issues?q=is%3Aissue) first, also the closed ones.
- **A security problem:** [report it privately](https://github.com/Fahed-Alhammadi/Remvanta/security/advisories/new).

Please leave out passwords, recovery codes, the line that adds a computer, tokens and personal data.

Only the [latest release](https://github.com/Fahed-Alhammadi/Remvanta/releases/latest) is supported. If yours is older, update first:
the problem may be gone.
