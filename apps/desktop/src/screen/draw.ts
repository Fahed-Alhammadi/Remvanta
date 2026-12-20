// Draws the other computer's screen. The app's Rust side hands over each picture as
// packed I420 (src-tauri/src/frames.rs); WebGL turns it into colours on the canvas.

export interface Planes { width: number; height: number; halfWidth: number; halfHeight: number; y: Uint8Array; u: Uint8Array; v: Uint8Array }

/** Splits a packed picture into its planes, without copying. Null when it is not a whole picture. */
export function planes(bytes: Uint8Array): Planes | null {
  if (bytes.byteLength < 8) return null;
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const width = view.getUint32(0, true);
  const height = view.getUint32(4, true);
  if (width === 0 || height === 0 || width > 16384 || height > 16384) return null;
  const halfWidth = Math.ceil(width / 2);
  const halfHeight = Math.ceil(height / 2);
  const luma = width * height;
  const chroma = halfWidth * halfHeight;
  if (bytes.byteLength < 8 + luma + 2 * chroma) return null;
  return { width, height, halfWidth, halfHeight, y: bytes.subarray(8, 8 + luma), u: bytes.subarray(8 + luma, 8 + luma + chroma), v: bytes.subarray(8 + luma + chroma, 8 + luma + 2 * chroma) };
}

const VERTEX = `
attribute vec2 corner;
varying vec2 at;
void main() {
  at = vec2((corner.x + 1.0) / 2.0, (1.0 - corner.y) / 2.0);
  gl_Position = vec4(corner, 0.0, 1.0);
}`;

// BT.601, limited range: what the core's decoder gives for a screen.
const FRAGMENT = `
precision mediump float;
varying vec2 at;
uniform sampler2D ty;
uniform sampler2D tu;
uniform sampler2D tv;
void main() {
  float y = 1.164 * (texture2D(ty, at).r - 0.0625);
  float u = texture2D(tu, at).r - 0.5;
  float v = texture2D(tv, at).r - 0.5;
  gl_FragColor = vec4(y + 1.596 * v, y - 0.392 * u - 0.813 * v, y + 2.017 * u, 1.0);
}`;

/** Paints pictures on one canvas. The canvas takes the size of the picture; CSS scales it. */
export class Painter {
  private readonly gl: WebGLRenderingContext | null;
  private readonly textures: WebGLTexture[] = [];
  private width = 0;
  private height = 0;

  constructor(private readonly canvas: HTMLCanvasElement) {
    this.gl = canvas.getContext("webgl", { alpha: false, antialias: false, preserveDrawingBuffer: true });
    const gl = this.gl;
    if (!gl) return;
    const program = gl.createProgram()!;
    for (const [type, source] of [[gl.VERTEX_SHADER, VERTEX], [gl.FRAGMENT_SHADER, FRAGMENT]] as const) {
      const shader = gl.createShader(type)!;
      gl.shaderSource(shader, source);
      gl.compileShader(shader);
      gl.attachShader(program, shader);
    }
    gl.linkProgram(program);
    gl.useProgram(program);
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]), gl.STATIC_DRAW);
    const corner = gl.getAttribLocation(program, "corner");
    gl.enableVertexAttribArray(corner);
    gl.vertexAttribPointer(corner, 2, gl.FLOAT, false, 0, 0);
    // Rows of a plane are not padded to four bytes.
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
    ["ty", "tu", "tv"].forEach((name, unit) => {
      const texture = gl.createTexture()!;
      gl.activeTexture(gl.TEXTURE0 + unit);
      gl.bindTexture(gl.TEXTURE_2D, texture);
      for (const [key, value] of [[gl.TEXTURE_MIN_FILTER, gl.LINEAR], [gl.TEXTURE_MAG_FILTER, gl.LINEAR], [gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE], [gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE]] as const) gl.texParameteri(gl.TEXTURE_2D, key, value);
      gl.uniform1i(gl.getUniformLocation(program, name), unit);
      this.textures.push(texture);
    });
  }

  /** False when this computer cannot draw (no WebGL). */
  get works(): boolean { return this.gl !== null; }

  /** The size of the last picture, or zeros before the first. */
  size(): { width: number; height: number } { return { width: this.width, height: this.height }; }

  /** Draws one packed picture. Returns false when it was not a whole picture. */
  paint(bytes: Uint8Array): boolean {
    const gl = this.gl;
    const picture = planes(bytes);
    if (!gl || !picture) return false;
    if (picture.width !== this.width || picture.height !== this.height) {
      this.width = this.canvas.width = picture.width;
      this.height = this.canvas.height = picture.height;
      gl.viewport(0, 0, picture.width, picture.height);
    }
    const parts: [Uint8Array, number, number][] = [[picture.y, picture.width, picture.height], [picture.u, picture.halfWidth, picture.halfHeight], [picture.v, picture.halfWidth, picture.halfHeight]];
    parts.forEach(([data, width, height], unit) => {
      gl.activeTexture(gl.TEXTURE0 + unit);
      gl.bindTexture(gl.TEXTURE_2D, this.textures[unit]!);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.LUMINANCE, width, height, 0, gl.LUMINANCE, gl.UNSIGNED_BYTE, data);
    });
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    return true;
  }
}
