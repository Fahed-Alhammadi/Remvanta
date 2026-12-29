# 0024: A session goes through the server when nothing else gets through

Date: 2026-12-29. Status: accepted. The owner approved a way over port 443 with the design of 2026-12-26
([part 3](../superpowers/specs/2026-12-26-one-server-one-page-design.md)) and its building on 2026-12-28. The details here were decided while it was built.
It replaces point 11 of [0021](0021-one-server-one-page.md) (port 3478 stays) and the words about VP8 in that design.

## Why

A session needed port 3478 beside the web address, at home too: on one home network without it about 1 of 18 connections found no path. From outside, the
port had to be forwarded in the router. An ordinary web proxy cannot carry it, and a network that lets out only web traffic blocks it.

## Decision

1. **Port 443 at the owner's reverse proxy is enough.** The browser and the computer each open a second WebSocket to the server, `/ws/v1/tunnel`, and the server
   passes frames from one to the other. It carries all a session has: picture, sound, mouse, keys, clipboard and files. The server itself still speaks plain http on
   8080 behind the proxy.
2. **The server cannot read it.** The two ends make fresh keys for each tunnel, sign them with their device keys and seal every frame. The server sees the kind,
   size and time of each frame. [How two devices verify each other](../security/peer-binding.md#the-tunnel) has the details and the limits.
3. **Every session starts there.** So there is a picture at once, and nobody waits until WebRTC has given up. When WebRTC has shown a picture, the session moves to it. When WebRTC breaks, or
   nothing at all came by it for 2.5 seconds, the session goes on through the server, and later back again. The computer lets go of every key and button at a move. So the
   page waits with a move to WebRTC while something is held down on a tunnel that works, for example during a drag, for half a minute at most. A move away from a way that broke cannot wait.
4. **The page alone chooses the way,** so the two ends never disagree. It always says which one is used: "Direct", "Through the relay" or "Through the server (443)". For each computer it has a
   switch, "Always through the server".
5. **The pictures are H.264 and nothing else,** from an encoder of our own (OpenH264), as libwebrtc gives no encoded pictures out. The design wanted VP8 for browsers that cannot decode H.264. A second
   encoder on three systems is not worth it: such a browser goes on using WebRTC, and the page says so when somebody chose the server's way.
6. **The sound is Opus,** 20 ms in a packet, about 128 kbit/s.
7. **Mouse, keys and text come before everything else.** On a slow line the pictures become fewer, and in heavy motion narrower, but text stays sharp. Files take only what the pictures leave.
8. **The relay stays in the image, and its ports are off in the example.** Port 3478 and 49160 to 49179 are commented out in `docker-compose.yaml`, but only once
   the image 0.14.0 is published: new users take the example from `main` and the image `latest`, and an older image needs the port. An existing file goes on working unchanged.
9. **Older versions go on over WebRTC.** A computer with an app before 0.14.0, or a server before 0.14.0, does not know the tunnel, and nothing changes for it. It needs port 3478 as before.

## Ways turned down

- **The relay behind port 443.** An ordinary web proxy cannot carry it.
- **Try WebRTC first, and the server only after it failed.** That can take up to 20 seconds without a picture.
- **Only the server's way, without WebRTC.** All traffic would go through the server's line, also between two computers in one house, and a direct connection is faster.
- **Trust the server with the keys.** Simpler, but whoever takes over the server could then read sessions that were recorded.

## What is given up

- A session that goes through the server uses the server's line twice, in and out.
- One WebSocket is one queue: a picture that is already in it cannot be overtaken. On a slow line that is felt more than with WebRTC. The numbers are in
  [Features and limits](../features.md#when-a-session-goes-through-the-server).
- A device token of ten minutes stands in a header that a proxy can write into its log. The browser already sent it that way before, and it cannot set another header on a WebSocket.
  [How to keep it out of the log](../guides/https.md#keep-the-browsers-token-out-of-the-proxys-log).
- Two more libraries are built from source, OpenH264 and Opus. They bring nasm and CMake into the build.
- The app now has an H.264 encoder built from OpenH264's source on all three systems. OpenH264's BSD licence says nothing about patents, and Cisco says ([its FAQ](https://www.openh264.org/faq.html)) that it
  pays the H.264 patent fees only for the ready-made library that Cisco itself hands out. A build from source, such as this one, is not covered by that. The app's list of licenses says so too.

## Open

- Whether an H.264 encoder in the app needs more than that note is the owner's decision ([0003](0003-license-signing-distribution.md) asked for one before a release that has such an encoder).
- No outside security review has been done. Fresh reviewers read the tunnel, and what they found was fixed.
- What was tried and what was not is in [What has been tested](../tested.md).
