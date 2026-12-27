# The control channel

Input from the controller to the host travels on WebRTC data channels inside the session's
encrypted connection. It never passes through the server. The host opens both channels in
its offer; the controller opens none.

| Label | Delivery | Carries |
| --- | --- | --- |
| `control` | ordered, reliable | buttons, keys, scroll, `release` |
| `pointer` | unordered, no retransmission | pointer moves only |

Pointer moves may be lost when the network is slow: the next one replaces them. Nothing else
may be lost. A controller that has no `pointer` channel sends moves on `control`.

## Messages

Each message is one JSON object in a text frame, at most 512 bytes. A field that is not
listed here makes the whole message invalid.

| `t` | Fields | Meaning |
| --- | --- | --- |
| `move` | `x`, `y` | The pointer moved. |
| `button` | `button` (`left`, `right`, `middle`), `down`, `x`, `y` | A button went down or up at that place. |
| `scroll` | `dx`, `dy` | Scroll, in lines, each between -100 and 100. Positive `dy` goes towards the top of the document (a wheel turned away from you), positive `dx` towards its left edge. |
| `key` | `code`, `down` | A physical key, named by its W3C UI Events `code` (`KeyA`, `Enter`, `ShiftLeft`): letters and digits only, at most 32 characters. |
| `release` | none | Let go of every key and button. Sent when the viewer loses focus. |

`x` and `y` are fractions of the shared screen, from 0 to 1, with (0, 0) at the top left.
Neither side needs to know the other's resolution.

## What the host does with them

The host applies a message only when all of this is true:

- the peer is verified (see `docs/security/peer-binding.md`) and the session is connected;
- the grant the server signed for this session contains `control`, which means the person
  at the host approved it;
- the message parses, has no unknown field, and its values are in range.

Anything else is dropped without an answer. There is no message that runs a command, opens
a file or changes a setting: the channel carries the five kinds above and the questions
about screens below, and nothing more.

The host lets go of every key and button it is holding when the controller sends `release`,
when the connection is interrupted, and when the session ends for any reason.

## Choosing a screen

A host with more than one screen shares one of them at a time. Each session starts on the
first screen in the system's list. These three messages also travel on `control`. They
need only `view`, because they change what is watched, not what is done on the host.

| From | `t` | Fields | Meaning |
| --- | --- | --- | --- |
| controller | `displays` | none | Which screens are there? |
| controller | `display` | `id` | Share this screen from now on. |
| host | `displays` | `displays` (list of `id`, `name`), `current` | The answer to either: the screens in the system's order, and the `id` of the one that is shared. |

An `id` is the system's own number for the screen, as text of 1 to 20 digits. A `name` is
what the system calls the screen, at most 64 characters, and may be empty. The list has at
most 16 screens. An empty list (with an empty `current`) means the host offers no choice.
The host's message may be up to 4096 bytes. A controller ignores a list that breaks one of
these rules.

A host answers `display` with the list too, so a refused or unknown `id` shows as an
unchanged `current`. It answers at most 1000 of these two requests in a session. When the
screen changes, the host first lets go of every key and button it holds. From then on `x`
and `y` are fractions of the new screen, and the picture has that screen's size.

A controller asks once it shows the first picture, and again every second until it gets an
answer, at most ten times. A host that does not know these messages ignores them.

## The clipboard channel

A third data channel, `clipboard`, reliable and ordered. The host creates it only when the
session was granted the `clipboard` capability and the host passes its clipboard at all.
Without the channel there is no way to reach the clipboard.

It carries plain text only (UTF-8), at most 65,536 bytes, and only when the person at the
controller asks. Nothing is synchronised by itself and nothing is kept. One message is at
most 200,000 bytes of JSON.

| From | Message | Meaning |
| --- | --- | --- |
| controller | `{"t":"set","text":"..."}` | Put this text on the host's clipboard. |
| host | `{"t":"ok","bytes":N}` | Done. |
| controller | `{"t":"get"}` | Send the text that is on the host's clipboard. |
| host | `{"t":"text","text":"..."}` | The text. |
| host | `{"t":"error","code":"..."}` | `not_text` (empty, or not text), `too_large`, `busy`, `failed`. |

The host answers at most two requests a second and 200 a session (`busy` otherwise), and only while the session
is connected and verified. After each transfer it sends the server `session.activity` with the
direction and the size, which becomes the audit event `session.clipboard`. The text never goes
to the server. A controller accepts `text` only as the answer to its own `get`; anything else
from the host is dropped.

## The files channel

A fourth data channel, `files`, reliable and ordered. The host creates it only when the
session was granted the `files` capability and the host has a folder for received files.

Either side may offer a file. Without the right `browse` (below) there is no message that asks the
other side for one, so a file only leaves a computer because the person there chose it. The host takes what it was
granted to take. The controller answers each offer by hand.

Text messages (JSON, at most 2,048 bytes):

| From | Message | Meaning |
| --- | --- | --- |
| sender | `{"t":"offer","id":N,"name":"...","size":S}` | Offers a file. `id` is the sender's own number. |
| receiver | `{"t":"accept","id":N}` | Send it. |
| receiver | `{"t":"reject","id":N,"code":"..."}` | No, or stop: `bad_name`, `too_large`, `session_limit`, `busy`, `cancelled`. |
| sender | `{"t":"done","id":N,"sha256":"hex"}` | Every byte was sent. |
| receiver | `{"t":"saved","id":N}` | The size and the SHA-256 matched and the file has its name. |
| receiver | `{"t":"failed","id":N,"code":"..."}` | `disk`, `no_space` (the file would leave less than 256 MiB free), `checksum` or `bad_data`. What was received is removed. |
| sender | `{"t":"cancel","id":N}` | The sender stops. What was received is removed. |

Binary messages carry the file: 4 bytes transfer id, 4 bytes sequence number counted from 0
(both big-endian), then at most 32,768 bytes of the file. The sender waits while more than
1 MiB is queued in the channel.

Limits, enforced by the receiver: 1 GiB a file, 5 GiB and 500 files a session in each
direction, two files at once in each direction. With `browse` (below) 10,000 files and folders may go to the host, no faster than about 35 a second. A name may not start with a dot or hold
characters that are not drawn (such as the one that reverses the reading direction). On
macOS a saved file is marked as a download, so the system checks it before it first opens. A name is one path part of at most 200 bytes with no
`/ \ : * ? " < > |`, no control characters, no leading space, no trailing dot or space, not
`.` or `..` and not a Windows device name. A file with a taken name is saved as `name (2)`.

After each saved file the host sends the server `session.activity` with the direction and
the size, which becomes the audit event `session.file`. Names and contents never go to
the server.

### Browsing

A session that was granted `browse` as well (and `control`: a file put into any folder can be a program that
starts at the next sign-in) may look at the host's disk and ask for files. The host sees it with
the rights of the person signed in at its screen, never with those of the service that shares the computer. While
the lock screen or the sign-in screen is in front it answers `nobody`. Nothing is deleted, renamed or replaced.

| From | Message | Meaning |
| --- | --- | --- |
| controller | `{"t":"list","id":N,"path":"..."}` | What is in this folder? An empty path: where to begin. |
| host | `{"t":"listing","id":N,"path":"...","parent":"...","places":[{"n","p"}],"entries":[{"n","k","s","m"}],"cut":false,"last":true}` | Up to 200 entries a message; `last` ends it. `k` is `d` (folder), `f` (file) or `o` (other); `s` the size, `m` when it changed (Unix seconds), both left out when 0. `parent` is left out at the top. `places` (name and path) come with an empty path. `cut`: the folder holds more than the 10,000 that are listed. |
| controller | `{"t":"fetch","id":N,"path":"..."}` | Offer me this file. The host answers with an `offer` that has `"for":N`. |
| controller | `{"t":"make","id":N,"path":"...","name":"..."}` | Make a folder of this name in that folder (since 0.12; the host then says `"makes":true` in the listing that has `places`). |
| host | `{"t":"made","id":N,"path":"..."}` | It is there. A taken name gets a number, so nothing is ever put into a folder that was there before. The name follows the rules for file names. |
| host | `{"t":"refused","id":N,"code":"..."}` | `not_allowed`, `not_found`, `not_a_file`, `bad_path`, `nobody`, `busy`, `too_large`, `session_limit`, `failed`. |
| controller | `offer` with `"to":"..."` | Save it in this folder instead of the one for received files. |
| host | `{"t":"got","id":N,"bytes":B}` | So much of a file with `to` is on the disk, about every MiB. The controller sends at most 4 MiB ahead of it. |
| host | `{"t":"gone","code":"..."}` | Every file is off and no question will be answered: `nobody` (the screen was locked, or somebody else has it) or `failed`. Asking again starts afresh. |

A path is absolute, at most 4,096 bytes, without `..`, on a disk of the host: no network path and no device. The
name in an `offer` with `for` is the file's own and can hold anything the host's system allows: the receiver makes it
safe. Names and paths never go to the server. The host tells it about each file as before.

## Sound

Sound is not a data channel. In a session whose grant has `audio`, the host adds one audio
track to its offer, next to the picture: what the computer plays, 48 kHz, two channels.
The host never records a microphone. The track starts with the picture, so nothing is sent
before the peer is verified and the connection is up. A session without `audio` in its
grant has no audio track, and a controller opens its speakers only for a session whose
grant has `audio`.

The controller plays the track on its own speakers and can stop playing it at any time.
Stopping is local. A browser asks for `audio` only once the person turned it on, and sends
`{"t":"nosound"}` on `control` when they turn it off: the host then stops recording for the rest of the session.

If the host cannot record its sound, the session continues without it and the host shows
`AUDIO_UNAVAILABLE`.

## Not in this version

Text input by character (for keyboard layouts that differ between the two computers),
clipboard pictures and files, fetching whole folders, resuming a broken transfer and showing several
screens at once are later work. They will be added as new `t` values
or new channels; a host that does not know a value ignores the message.
