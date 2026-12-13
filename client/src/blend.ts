// Exact double-precision factors for each source alpha/color pair. Reusing
// them avoids the same divisions for every pixel of a full-plane relay.
const multiplyFactors = Float64Array.from({ length: 256 * 256 }, (_, index) => {
  const alpha = (index >>> 8) / 255;
  return 1 - alpha + alpha * (index & 255) / 255;
});

/** BYOND's BLEND_MULTIPLY masks the source by the destination alpha. Canvas
 * multiply instead draws the source wherever the destination is transparent.
 * Both buffers contain straight RGBA channels, as returned by getImageData. */
export function multiplyPixels(destination: Uint8ClampedArray, source: Uint8ClampedArray): void {
  for (let i = 0; i < destination.length; i += 4) {
    if (!destination[i + 3] || !source[i + 3]) continue;
    const alpha = source[i + 3] << 8;
    destination[i] *= multiplyFactors[alpha + source[i]];
    destination[i + 1] *= multiplyFactors[alpha + source[i + 1]];
    destination[i + 2] *= multiplyFactors[alpha + source[i + 2]];
  }
}

export function isOpaque(data: Uint8ClampedArray): boolean {
  for (let i = 3; i < data.length; i += 4) if (data[i] !== 255) return false;
  return true;
}

const scratch = new WeakMap<CanvasRenderingContext2D, HTMLCanvasElement>();

/** Draw one transformed, alpha-adjusted source onto an existing plane. */
export function drawMultiply(destination: CanvasRenderingContext2D, paint: (source: CanvasRenderingContext2D) => void, bounds?: [number, number, number, number], scale?: readonly [number, number]): void {
  const { width, height } = destination.canvas;
  const [sx, sy] = scale ?? [1, 1];
  const [x, y, w, h] = bounds ?? [0, 0, width / sx, height / sy];
  const left = Math.max(0, Math.floor(x * sx)), top = Math.max(0, Math.floor(y * sy));
  const right = Math.min(width, Math.ceil((x + w) * sx)), bottom = Math.min(height, Math.ceil((y + h) * sy));
  if (left >= right || top >= bottom) return;
  const background = destination.getImageData(left, top, right - left, bottom - top);
  // Canvas multiply has BYOND's result wherever the destination is opaque.
  if (isOpaque(background.data)) {
    destination.save();
    destination.globalCompositeOperation = 'multiply';
    paint(destination);
    destination.restore();
    return;
  }
  let canvas = scratch.get(destination);
  if (!canvas) {
    canvas = document.createElement('canvas');
    scratch.set(destination, canvas);
  }
  if (canvas.width !== width || canvas.height !== height) {
    canvas.width = width;
    canvas.height = height;
  }
  const source = canvas.getContext('2d', { willReadFrequently: true })!;
  source.clearRect(left, top, right - left, bottom - top);
  source.save();
  try {
    if (scale) {
      source.scale(sx, sy);
      source.imageSmoothingEnabled = destination.imageSmoothingEnabled;
    }
    paint(source);
  } finally { source.restore(); }
  const foreground = source.getImageData(left, top, right - left, bottom - top);
  multiplyPixels(background.data, foreground.data);
  destination.putImageData(background, left, top);
}
