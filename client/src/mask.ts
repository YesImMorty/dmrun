/** BYOND centers an alpha mask over the filtered image before applying x/y;
 * canvas coordinates increase downward, unlike BYOND's y offset. */
export function alphaMaskOffset(width: number, height: number, maskWidth: number, maskHeight: number, x = 0, y = 0): [number, number] {
  return [(width - maskWidth) / 2 + x, (height - maskHeight) / 2 - y];
}
