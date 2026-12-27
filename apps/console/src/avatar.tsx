import { initials } from "./format";
import { displayName } from "./session";

/** A person's picture, or the first letters of their name. It says nothing a screen reader has not read beside it. */
export function Avatar({ user, large }: { user: { id: string; username: string; display_name?: string; picture?: number }; large?: boolean }) {
  const size = large ? " large" : "";
  return user.picture
    ? <img className={`avatar${size}`} src={`/api/v1/users/${user.id}/picture?at=${user.picture}`} alt="" />
    : <span className={`avatar${size}`} aria-hidden="true">{initials(displayName(user))}</span>;
}

/** How large a picture is kept. It is shown much smaller, also on a sharp screen. */
const SIDE = 256;

/** Cuts the middle out of a picture and makes it small, before it goes to the server. */
export async function squarePicture(file: Blob): Promise<Blob> {
  const picture = await createImageBitmap(file).catch(() => undefined);
  if (!picture) throw new Error("This file is not a picture this browser can read. Use a PNG, JPEG or WebP.");
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = SIDE;
  const side = Math.min(picture.width, picture.height);
  const draw = canvas.getContext("2d")!;
  draw.imageSmoothingQuality = "high";
  draw.drawImage(picture, (picture.width - side) / 2, (picture.height - side) / 2, side, side, 0, 0, SIDE, SIDE);
  picture.close();
  const small = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, "image/png"));
  if (!small) throw new Error("The picture could not be made small enough.");
  return small;
}
