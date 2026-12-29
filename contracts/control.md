# The control channel

Input from the controller to the host travels on WebRTC data channels inside the session's
encrypted connection. The host opens both channels in its offer; the controller opens none.
A web page can also use the session's tunnel, a second path that goes through the server in frames the
server cannot open. It carries the same messages: see "The tunnel" below.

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

After each saved file the host sends the server `session.activity` with the direction and the size, which becomes the audit
event `session.file`. After 20 files at once and 5 a second, and while the server is away, it adds them up and sends sums instead, once a
second and before the end of the session, with the number of `files` each stands for. Names and contents never go to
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
safe. Names and paths never go to the server. The host tells it the sizes as before.

## The tunnel

A session between a computer and the web page can have two paths: WebRTC, and the tunnel. Both ends open a
WebSocket to the server (`/ws/v1/tunnel` in `openapi.yaml`), and the server passes on what it cannot open. The keys,
`tunnel.offer` and `tunnel.answer` are in `docs/security/peer-binding.md`.

**Who has one.** A page that can decode H.264 adds `"tunnel": 1` to its `rtc.hello`. Only then does the host offer a tunnel,
and it does so before its `rtc.offer`. So a page that gets an `rtc.offer` first knows that this host has none, and the
session uses WebRTC only.

**Again after a cut.** Only the host offers. When a tunnel broke, or the page's first frame did not come within 10 seconds,
the host offers the next one with `n` + 1 and new keys, after 0, 1, 2 and then every 5 seconds, for as long as the
session lives. It takes only an answer with exactly the `n` it offered last: a lower one is left out, a higher one
and every failed check end the session with `peer_unverified`. When the server answers the connection with something that
means it has no tunnel (200, 400, 403, 404, 409), the host offers no more.

### Frames

A frame is one binary message: 1 byte kind, 8 bytes counter, then the sealed content, at most 32,768 bytes of it. Anything
but exactly the next counter ends the tunnel.

| Kind | Content |
| --- | --- |
| 1 `control` | One message of the control channel, or one of those below. |
| 2 `clipboard` | A piece of a message of the clipboard channel. |
| 3, 4 `files` | A piece of a text (3) or binary (4) message of the files channel. |
| 5 `picture` | 1 byte flags (1: last piece, 2: whole picture), 4 bytes picture number (big-endian), then a piece of H.264 (Annex B). |
| 6 `sound` | 4 bytes packet number (big-endian), then one Opus packet of 20 ms. |

A piece of kinds 2 to 4 begins with one byte: 1 for the last piece of its message, 0 for every other. Pieces of one kind
come in order; frames of other kinds may stand between them. The host sends what waits in the order control, sound,
clipboard, picture, files. An end that gets a longer message than this ends the tunnel:

| | Page to host | Host to page |
| --- | --- | --- |
| Clipboard | 200,000 bytes | 200,000 bytes |
| Files, text | 65,536 bytes | 1 MiB |
| Files, binary | 40,000 bytes | 40,000 bytes |
| Picture | | 16 MiB |

A piece shorter than 1,024 bytes that is not the last of its message ends the tunnel too.

### The path

| From | Message | Meaning |
| --- | --- | --- |
| host | `{"t":"can","clipboard":true,"files":true}` | The first message on each tunnel: what a WebRTC session would have a channel for. The page offers neither before it. |
| page | `{"t":"path","to":"tunnel","m":M}` | From now on this path is used: `tunnel` or `rtc`. |
| page | `{"t":"sound"}` | The page can play the sound that comes on this tunnel, and wants it. |
| page | `{"t":"soundless"}` | It turned out that it cannot play it: no more sound on this tunnel. |
| page | `{"t":"ack","n":N}` | Picture N was shown. It counts for all before it. |
| page | `{"t":"key","n":N}` | Send a whole picture. N is the last one that arrived, shown or not, 0 for none. |
| page | `{"t":"held"}` | A key or button is still held down through the tunnel. Once a second as long as that is so. |
| both | `{"t":"read","bytes":B,"at":T}` | So many bytes of files (the content of kinds 3 and 4) were read on this tunnel so far, the newest of them at T: whole milliseconds of the sender's own clock, which never goes back. |

The page alone chooses the path. A session begins on the tunnel. The page moves to `rtc` once WebRTC has shown a picture,
and back when WebRTC breaks or nothing at all came by it for 2.5 seconds. `M` begins at 1 and grows with each move, over all tunnels of the session.

- The page's first message on each tunnel is `path` with the present path and its number. The host sends nothing but
  control before it, and drops everything else that comes before it.
- A move to `rtc` is sent on WebRTC's control channel first, before any input there, and on the tunnel too. A move to
  `tunnel` is sent on the tunnel only. After each move the page asks `displays` again.
- The host keeps the highest number. A lower one changes nothing, and neither does one that names the path already in use:
  only its number is kept. With each change of the path the host lets go of every key and button, and so it does when
  the path in use breaks. So the page puts off a move to `rtc` while something is held down on a tunnel that works, for 30
  seconds at most.
- More than 10 `path` messages at once and 2 a second after that end the tunnel. On WebRTC they are ignored.
- While something is held down that was pressed through the tunnel, and nothing was read from the tunnel for 4 seconds, the host
  lets go of everything. So a line that goes away without a word leaves no key down.
- Input, `display` and clipboard messages count on WebRTC only when the last `path` that came there has the highest
  number and while WebRTC is connected, and on the tunnel only when the highest number says `tunnel`. So keys that were stuck in one path do
  nothing later. In a session without a tunnel there is no `path`, and everything counts as before.
- A clipboard message can overtake the `path` on WebRTC, because it has a channel of its own. The host keeps one for up
  to a second until the `path` came, and answers `busy` after that.
- The host sends its screens (`displays`) unasked each time its capture has begun, because a question can come before they are known.
- The host answers on the path in use, clipboard requests on the path they came by. The page takes `displays` and clipboard
  answers from either.
- Both ends report the route to the server after a move, `server` for the tunnel. The host does so once a second at most, and then what is true at that moment.
- With neither path for 30 seconds the session ends with `connection_lost`. Whatever ends a session ends both paths at once.
  Nothing from before a cut is sent again.

### Pictures

Numbers begin at 1 on each tunnel and grow by exactly one. The first picture is a whole one, and so is the first after each
move to the tunnel. The size may change with any whole picture. The host encodes only while the tunnel is the path in use: it stops
within a second of a move to `rtc`. It sends no more than a few pictures ahead of the page's `ack`, and a screen that
does not change costs nothing. A page in the background neither decodes nor acknowledges; it asks with `key` when it is back.

While both paths are up and the tunnel is used, WebRTC gets every picture too, the last one at once and again several
times a second when the screen stands still, so that the page can move.

### Files

The page chooses the path with its first files message, and it stays for the rest of the session, also when the picture moves.
When that path is cut, every file under way fails and what was received of it is removed. The page may then choose
again; a path that was left is not used again. The limits of the session count on, also with `browse`: what passed
before a cut still counts. The host offers no file of its own before the page has chosen.

On the tunnel files make room for the mouse and the picture, which go through the same connection. Their messages go in pieces of
at most 8,192 bytes, with the byte in front. The end that receives files says how much it has read and when (`read`), after each 8 KB or 100 ms, whichever is first.
The sender lets at most a window of bytes be on the way: 64 KB at first. For each `read` it takes `at` minus the time by its own clock at which it sent
the newest of those bytes. The two clocks need not agree: only how this difference changes counts. The smallest one is the way, of the
present 30 seconds and the 30 before them. The first of these stretches ends after 2 seconds already, as a file can begin behind a picture and would take
that wait for the way. Each new one begins with at most 16 KB on the way, until a piece sent after its beginning was read, else what still stands
in the line would become the way. Until then the window does not grow, but it can shrink: the line can have become slow just then. With less than 100 ms more than the way the window grows by what was read, up to 4 MB, but
only when at least half of it was on the way before this `read`: many small files must not open it without having tested the line. With more than 250 ms
more it shrinks to 0.7 of itself, at most once for each time of the way there and back, and never under 16 KB. So a `read` that is held up behind
pictures does not count against the file, and a way that became longer for good is learnt. Both ends are held to the examples in `vectors/files-window.json`.

## Sound

Sound is not a data channel. In a session whose grant has `audio`, the host adds one audio
track to its offer, next to the picture: what the computer plays, 48 kHz, two channels.
The host never records a microphone. The track starts with the picture, so nothing is sent
before the peer is verified and the connection is up. A session without `audio` in its
grant has no audio track, and a controller opens its speakers only for a session whose
grant has `audio`.

The controller plays the track on its own speakers and can stop playing it at any time.
Stopping is local. A browser asks for `audio` only once the person turned it on, and sends
`{"t":"nosound"}` on `control` when they turn it off: the host then stops recording for the rest of the session. In a session
with a tunnel it says so again after each `path` that moves and on each new tunnel, as the host may have missed it.

**On the tunnel** the host sends sound only in a session with `audio`, only while the tunnel is the path in use, and only after the page
sent `sound` on this very tunnel, and since the last move. A page sends it once its player runs, so not while the browser still waits for a click. One that cannot
play it does not send it, and tells the person. When that turns out later it sends `soundless`: the host stops recording for this tunnel and
takes no `sound` on it any more. WebRTC's own sound and the next tunnel are not touched by that. There is one recording, which goes to the path in
use: over a move sound may be missing for up to half a second, and it is never sent twice. While neither path that is used wants sound, nothing is recorded.

- A packet is Opus, 20 ms, 48 kHz, two channels, about 128 kbit/s, at most 1,276 bytes. A longer or empty one, or a number that does not grow, ends the tunnel.
- The number is a place in time. The first packet of a tunnel is 1, and each 20 ms after it is one more, also when nothing is sent for them: silence
  after its first 200 ms, what the computer did not hand over, sound that was left out, and the time on the other path.
- Sound that waited at the host for more than 200 ms is not sent. It never ends the tunnel, however slow that is.
- The page plays each packet at its number, with a reserve of 60 ms. What comes up to 200 ms after its moment makes the reserve longer. What comes later is left out,
  until for a whole second everything did: then the way has become longer, and the page begins anew. A reserve that was longer than needed for 5 to 10 seconds is cut.

The host records its default output, and goes over to the new one when that changes or is lost (headphones, a dock): sound is missing for a moment then.
If it cannot record its sound, also not after trying for about 10 seconds, the session continues without it and the host shows
`AUDIO_UNAVAILABLE`.

## Not in this version

Text input by character (for keyboard layouts that differ between the two computers),
clipboard pictures and files, fetching whole folders, resuming a broken transfer and showing several
screens at once are later work. They will be added as new `t` values
or new channels; a host that does not know a value ignores the message.
