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
connect when nobody is here" is on for an added computer (since 0.11.0 the switch
is called "Allow access to this computer"), off otherwise. A computer someone works at is not
restarted under them unless they say so.

The rules, which hold on every system:

1. Never while someone is connected to this computer, or is asking for it. (Until 0.11.0 also: while this computer controls
   another one.) The version waits and goes in when the last session has ended.
2. The download is checked against the project's update key first, exactly as for a pressed restart.
3. The app comes back with a window only when one was open. On Windows the installer shows nothing.
4. A version is tried on the computer first, and one that does not work there is not installed
   ([0019](0019-try-before-install.md)). It is tried three times at most, so it cannot restart the app for ever.
5. The log says when a version was installed this way.
6. "Update automatically" off turns this off too: nothing is looked for, so nothing is installed.

## How it works

Before it starts again, the app writes into `update-alone` in its state folder whether a window was open. The copy
that starts next finds the note, removes it and shows its window or none. A note older than ten minutes is from an
install that never came back and does not count. During an update the Windows installer shows nothing at all: a box
nobody can answer would keep the computer out of reach.

## What this costs

A broken release reaches every computer with the switch on by itself. What limits the damage: the signature check,
the trial of [0019](0019-try-before-install.md), and the habit of updating one near computer first.

## Not decided here

Other projects keep the rule that an app never restarts by itself. This is Remvanta's exception.
