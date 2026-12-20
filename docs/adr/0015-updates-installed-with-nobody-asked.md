# 0015: A computer may install an update with nobody asked

Date: 2026-12-20. Status: accepted. The owner chose it on 2026-12-20 ("we can put a switch on off auto update
and install"), for the same reason as [0013](0013-unattended-trusts-the-server.md): his computers are far
from him and nobody sits at them. It adds to [0010](0010-updates-on-windows-and-linux.md), which let the app
restart only when a person pressed "Restart to update". With that rule alone a far computer never updates.

## Decision

Settings has a second switch under "Update automatically": **Install updates without asking**.

- **Off:** as before. The new version is downloaded and checked, and waits for "Restart to update".
- **On:** the app puts the downloaded version in place and starts again by itself.

Until a person touches the switch it follows the computer's use: on when "People in this computer's group can
connect when nobody is here" is on for an added computer, off otherwise. A computer someone works at is not
restarted under them unless they say so.

The rules, which hold on every system:

1. Never while someone is connected to this computer, is asking for it, or while this computer controls
   another one. The version waits and goes in when the last session has ended.
2. The download is checked against the project's update key first, exactly as for a pressed restart.
3. The app comes back without a window. On Windows the installer shows nothing either.
4. A version is installed this way once. If the app starts again and is offered the same version, it waits
   for a person. Otherwise a version that does not take would restart the app for ever.
5. The log says when a version was installed this way.
6. "Update automatically" off turns this off too: nothing is looked for, so nothing is installed.

## How it works

Before installing, the app writes the version into `update-alone` in its state folder. The copy that starts
next finds the note, shows no window and renames it to `update-alone.tried`, which is what rule 4 reads. A
note older than ten minutes is from an install that never came back and does not hide the window. The Windows
installer looks for the same note and runs silently when it is there.

## What this costs

A broken release reaches every computer with the switch on by itself, and such a computer may then be out of
reach. Nothing here rolls a version back. What limits the damage: the signature check, rule 4, and the habit
of updating one near computer first. A roll-back when the new version cannot reach its server is left for
later.

## Not decided here

Other projects keep the rule that an app never restarts by itself. This is Remvanta's exception.
