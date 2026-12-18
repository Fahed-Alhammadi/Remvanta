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
a file or changes a setting: the channel carries the five kinds above and nothing more.

The host lets go of every key and button it is holding when the controller sends `release`,
when the connection is interrupted, and when the session ends for any reason.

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

The host answers at most two requests a second (`busy` otherwise), and only while the session
is connected and verified. After each transfer it sends the server `session.activity` with the
direction and the size, which becomes the audit event `session.clipboard`. The text never goes
to the server. A controller accepts `text` only as the answer to its own `get`; anything else
from the host is dropped.

## Not in this version

Text input by character (for keyboard layouts that differ between the two computers),
clipboard pictures and files, file transfer and multiple screens are later work. They will be added as new `t` values
or new channels; a host that does not know a value ignores the message.
