/** Recognize the row-major, tile-spaced rectangle produced by screen_loc. */
export function tileGrid(positions: readonly [number, number][], tile: number): [number, number] | null {
  if (positions.length < 2) return null;
  const [x, y] = positions[0];
  let columns = 0;
  while (columns < positions.length && positions[columns][1] === y) columns++;
  if (positions.length % columns) return null;
  const rows = positions.length / columns;
  for (let i = 0; i < positions.length; i++) {
    if (positions[i][0] !== x + (i % columns) * tile || positions[i][1] !== y + Math.floor(i / columns) * tile) return null;
  }
  return [columns, rows];
}

/** Draw a screen_loc rectangle. x/y are the upper left of its bottom tile. */
export function drawTileGrid(ctx: CanvasRenderingContext2D, image: CanvasImageSource, x: number, y: number, width: number, height: number, grid: [number, number], tile: number): void {
  const [columns, rows] = grid;
  if (width === tile && height === tile) {
    const pattern = ctx.createPattern(image, 'repeat');
    if (pattern) {
      ctx.save();
      ctx.translate(x, y - (rows - 1) * tile);
      ctx.fillStyle = pattern;
      ctx.fillRect(0, 0, columns * tile, rows * tile);
      ctx.restore();
      return;
    }
  }
  for (let row = 0; row < rows; row++) for (let column = 0; column < columns; column++) {
    ctx.drawImage(image, x + column * tile, y - row * tile);
  }
}
