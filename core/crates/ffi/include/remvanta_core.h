/* The C interface of Remvanta's engine. The native apps (Swift, C#, C++) use only this.
 *
 * Rules:
 *  - Strings are UTF-8 and end with a zero byte. A string given to a callback is only valid
 *    during that call: copy it.
 *  - Callbacks arrive on the engine's own threads, never on the caller's. Go to your user
 *    interface thread before touching anything visible.
 *  - No function here unwinds or throws. A failure is a null pointer, a zero, or an "error"
 *    event.
 *  - Commands and events are JSON. Their shapes are in docs/core-interface.md.
 */
#ifndef REMVANTA_CORE_H
#define REMVANTA_CORE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Changes when a function or a callback here changes shape. An app refuses to start with a
 * library whose number is not the one it was built for. */
#define REMVANTA_ABI_VERSION 1
uint32_t remvanta_abi_version(void);

/* The engine's version, for the About screen's diagnostics. Never freed. */
const char *remvanta_core_version(void);

typedef struct RemvantaEngine RemvantaEngine;

/* One event, as a JSON object with an "event" field. */
typedef void (*remvanta_event_fn)(void *context, const char *json);

/* One decoded picture of a session's screen, as 32-bit BGRA rows (the byte order of
 * kCVPixelFormatType_32BGRA and of a Windows DIB). `stride` is the bytes per row.
 * `session_id` is 16 bytes. The pixels are only valid during the call. */
typedef void (*remvanta_frame_fn)(void *context, const uint8_t *session_id, uint32_t width, uint32_t height,
                                  const uint8_t *bgra, uint32_t stride);

/* The computer's secure hardware for this device's key (the Secure Enclave, a TPM). An app
 * that can reach it gives the core one function, before it starts an engine. The key is a
 * P-256 key that never leaves the hardware; the core keeps only a handle, which is whatever
 * bytes the app needs to find the key again (at most 4096). An app without such hardware
 * does not call this, and the key is then a file only the user's account can read.
 *
 * `operation`:
 *   1 create      makes a key.                         Writes its handle.
 *   2 public key  `handle`.                            Writes the 65-byte uncompressed point.
 *   3 sign        `handle`, `message`.                 Writes 64 bytes, r then s: ECDSA over
 *                                                      SHA-256 of the message.
 *   4 delete      `handle`. Removes the key.           Writes nothing.
 * Returns the number of bytes written to `out`, or a negative number when it cannot. It may
 * be called from any thread, and must not ask the person for anything: sessions start
 * while nobody is at the computer. */
typedef int32_t (*remvanta_key_fn)(void *context, int32_t operation, const uint8_t *handle, size_t handle_length,
                                   const uint8_t *message, size_t message_length, uint8_t *out, size_t capacity);
void remvanta_set_key_store(remvanta_key_fn function, void *context);

/* Starts an engine. `config_json`:
 *   {"state_dir": "...", "platform": "macos", "os_version": "...", "app_version": "...",
 *    "computer_name": "...", "can_host": true, "system_input": true}
 * `on_frame` may be null for an app that never shows a remote screen.
 * Returns null if the configuration is not valid or the state folder cannot be used. */
RemvantaEngine *remvanta_engine_start(const char *config_json, void *context, remvanta_event_fn on_event,
                                      remvanta_frame_fn on_frame);

/* Sends one command, a JSON object with a "cmd" field. Returns 1 if it was accepted for
 * processing, 0 if it could not be read. The answer, if any, arrives as an event. */
int32_t remvanta_engine_send(RemvantaEngine *engine, const char *command_json);

/* Ends every session, disconnects and frees the engine. No callback arrives after this
 * returns. The pointer must not be used again. */
void remvanta_engine_stop(RemvantaEngine *engine);

/* What the operating system allows right now: 1 allowed, 0 not allowed or not known. */
int32_t remvanta_permission_screen(void);
int32_t remvanta_permission_control(void);

/* Shows the system's own request. Call only from the person's own action. Returns 1 if
 * the permission is already there. */
int32_t remvanta_request_screen(void);
int32_t remvanta_request_control(void);

/*
 * Keyboard helpers for a controller. They give the control channel's name ("KeyA",
 * "ArrowLeft") for a physical key, written into `out` with a terminating NUL. The result is
 * the name's length, or 0 when the key has no name or `out` is too small (33 bytes is
 * always enough).
 *   evdev:   the Linux key number, which is an X11 or xkb key code minus 8.
 *   windows: the scan code of a key message and whether its "extended" bit is set.
 */
int32_t remvanta_key_from_evdev(uint16_t number, char *out, size_t capacity);
int32_t remvanta_key_from_windows(uint16_t scan, int32_t extended, char *out, size_t capacity);

#ifdef __cplusplus
}
#endif

#endif
