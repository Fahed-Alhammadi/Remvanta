// How the remote computer's picture and the room on the page are fitted to each other.

export interface Size { width: number; height: number }

/**
 * The screen size to ask the remote computer for: the room there is on the page, in whole
 * pixels, within what a remote desktop accepts. Windows wants an even width.
 */
export function wantedSize(room: Size): Size {
  const within = (n: number, low: number) => Math.min(4096, Math.max(low, Math.floor(n) || 0));
  const width = within(room.width, 640);
  return { width: width - (width % 2), height: within(room.height, 480) };
}

/** How much to shrink the remote picture so that all of it shows. It is never enlarged. */
export function fitScale(room: Size, picture: Size): number {
  if (picture.width <= 0 || picture.height <= 0 || room.width <= 0 || room.height <= 0) return 1;
  return Math.min(1, room.width / picture.width, room.height / picture.height);
}
