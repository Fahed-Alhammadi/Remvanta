// The part of guacamole-common-js (Apache Guacamole's browser library) that the console
// uses. The package ships no types of its own.
declare module "guacamole-common-js" {
  namespace Guacamole {
    class Status { code: number; message?: string }
    class Tunnel {
      onerror: ((status: Status) => void) | null;
      onstatechange: ((state: number) => void) | null;
    }
    class WebSocketTunnel extends Tunnel { constructor(url: string) }
    class InputStream {}
    class OutputStream {}
    class StringReader { constructor(stream: InputStream); ontext: ((text: string) => void) | null; onend: (() => void) | null }
    class StringWriter { constructor(stream: OutputStream); sendText(text: string): void; sendEnd(): void }
    class BlobReader { constructor(stream: InputStream, mimetype: string); onend: (() => void) | null; getBlob(): Blob }
    class Display {
      getElement(): HTMLElement;
      getWidth(): number;
      getHeight(): number;
      getScale(): number;
      scale(scale: number): void;
      onresize: ((width: number, height: number) => void) | null;
      drawStream: (layer: unknown, x: number, y: number, stream: InputStream, mimetype: string) => void;
      drawBlob(layer: unknown, x: number, y: number, blob: Blob): void;
    }
    class Client {
      constructor(tunnel: Tunnel);
      connect(data?: string): void;
      disconnect(): void;
      getDisplay(): Display;
      sendKeyEvent(pressed: 0 | 1, keysym: number): void;
      sendMouseState(state: Mouse.State, applyDisplayScale?: boolean): void;
      sendSize(width: number, height: number): void;
      createClipboardStream(mimetype: string): OutputStream;
      onstatechange: ((state: number) => void) | null;
      onerror: ((status: Status) => void) | null;
      onclipboard: ((stream: InputStream, mimetype: string) => void) | null;
    }
    class Keyboard {
      constructor(element: Element | Document);
      onkeydown: ((keysym: number) => boolean | void) | null;
      onkeyup: ((keysym: number) => void) | null;
      reset(): void;
    }
    class Mouse {
      constructor(element: Element);
      onEach(types: string[], listener: (event: Mouse.Event) => void): void;
    }
    namespace Mouse {
      class State { x: number; y: number; left: boolean; middle: boolean; right: boolean; up: boolean; down: boolean }
      interface Event { state: State }
      class Touchscreen {
        constructor(element: Element);
        onEach(types: string[], listener: (event: Event) => void): void;
      }
    }
  }
  export default Guacamole;
}
