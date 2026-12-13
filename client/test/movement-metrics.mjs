/** Speed in map pixels per second, sampled on presentation frames during a walk. */
export function movementMetrics(frames) {
  const speeds = [];
  for (let i = 1; i < frames.length; ++i) {
    const dt = frames[i].now - frames[i - 1].now;
    if (dt > 0) speeds.push(Math.abs(frames[i].camera - frames[i - 1].camera) * 1000 / dt);
  }
  if (!speeds.length) throw new Error('movement metrics need two distinct frame times');
  const sorted = [...speeds].sort((a, b) => a - b);
  const median = sorted[Math.floor(sorted.length / 2)];
  const mean = speeds.reduce((sum, v) => sum + v, 0) / speeds.length;
  const velocitySD = Math.sqrt(speeds.reduce((sum, v) => sum + (v - mean) ** 2, 0) / speeds.length);
  const threshold = median * .25;
  const hitchCount = speeds.filter((v, i) => v < threshold && (i === 0 || speeds[i - 1] >= threshold)).length;
  return { frames: frames.length, mean, velocitySD, hitchCount, slowFrames: speeds.filter(v => v < threshold).length };
}
