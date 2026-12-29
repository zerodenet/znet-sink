/**
 * @typedef {{ delay: number, at: number, selectedTag?: string }} DelayEntry
 * @typedef {{ x: number, y: number, delay: number, alive: boolean, index: number }} SparkPoint
 * @typedef {{ linePath: string, areaPath: string, points: SparkPoint[] }} SparkSegment
 * @typedef {{
 *   width: number,
 *   height: number,
 *   baselineY: number,
 *   minDelay: number,
 *   maxDelay: number,
 *   points: SparkPoint[],
 *   segments: SparkSegment[],
 * }} Sparkline
 */

/**
 * Compute Fritsch-Carlson monotone cubic Bezier path for a sorted run of points.
 * Guarantees smooth curves that never overshoot local extrema.
 * @param {SparkPoint[]} run
 */
function buildMonotoneLinePath(run) {
  if (run.length === 0) return '';
  if (run.length === 1) return `M ${run[0].x.toFixed(1)} ${run[0].y.toFixed(1)}`;
  if (run.length === 2) {
    return `M ${run[0].x.toFixed(1)} ${run[0].y.toFixed(1)} L ${run[1].x.toFixed(1)} ${run[1].y.toFixed(1)}`;
  }

  const n = run.length;
  /** @type {number[]} */
  const dx = [];
  /** @type {number[]} */
  const slopes = [];
  for (let i = 0; i < n - 1; i++) {
    const deltaX = run[i + 1].x - run[i].x || 1;
    dx.push(deltaX);
    slopes.push((run[i + 1].y - run[i].y) / deltaX);
  }

  /** @type {number[]} */
  const tangents = new Array(n).fill(0);
  tangents[0] = slopes[0];
  tangents[n - 1] = slopes[n - 2];
  for (let i = 1; i < n - 1; i++) {
    if (slopes[i - 1] * slopes[i] <= 0) {
      tangents[i] = 0;
    } else {
      tangents[i] = (slopes[i - 1] + slopes[i]) / 2;
    }
  }

  for (let i = 0; i < n - 1; i++) {
    const s = slopes[i];
    if (s === 0) {
      tangents[i] = 0;
      tangents[i + 1] = 0;
      continue;
    }
    const a = tangents[i] / s;
    const b = tangents[i + 1] / s;
    const h = Math.hypot(a, b);
    if (h > 3) {
      const scale = 3 / h;
      tangents[i] = scale * a * s;
      tangents[i + 1] = scale * b * s;
    }
  }

  let d = `M ${run[0].x.toFixed(1)} ${run[0].y.toFixed(1)}`;
  for (let i = 0; i < n - 1; i++) {
    const step = dx[i] / 3;
    const cp1x = run[i].x + step;
    const cp1y = run[i].y + tangents[i] * step;
    const cp2x = run[i + 1].x - step;
    const cp2y = run[i + 1].y - tangents[i + 1] * step;
    d += ` C ${cp1x.toFixed(1)} ${cp1y.toFixed(1)}, ${cp2x.toFixed(1)} ${cp2y.toFixed(1)}, ${run[i + 1].x.toFixed(1)} ${run[i + 1].y.toFixed(1)}`;
  }
  return d;
}

/**
 * Build normalized points and smooth curve segments for the delay sparkline.
 * Failed samples break the line cleanly instead of plunging to zero.
 * @param {DelayEntry[]} history
 * @param {number} [width]
 * @param {number} [height]
 * @returns {Sparkline}
 */
export function buildSparkline(history, width = 228, height = 56) {
  const padX = 6;
  const padTop = 8;
  const padBottom = 10;
  const baselineY = height - 4;
  const plotWidth = Math.max(1, width - padX * 2);
  const plotHeight = Math.max(1, height - padTop - padBottom);

  const aliveDelays = history.filter((entry) => entry.delay > 0).map((entry) => entry.delay);
  const minDelay = aliveDelays.length ? Math.min(...aliveDelays) : 0;
  const maxDelay = aliveDelays.length ? Math.max(...aliveDelays) : 1;

  let domainMin = 0;
  let domainMax = 1;
  if (aliveDelays.length > 0) {
    const spread = maxDelay - minDelay;
    if (spread < 24) {
      const mid = (minDelay + maxDelay) / 2;
      const halfSpan = Math.max(20, Math.round(mid * 0.25));
      domainMin = Math.max(0, mid - halfSpan);
      domainMax = mid + halfSpan;
    } else {
      domainMin = Math.max(0, minDelay - spread * 0.18);
      domainMax = maxDelay + spread * 0.14;
    }
  }
  const domainSpan = Math.max(1, domainMax - domainMin);

  /** @type {SparkPoint[]} */
  const points = history.map((entry, index) => {
    const x = history.length === 1
      ? width / 2
      : padX + (index / (history.length - 1)) * plotWidth;
    const alive = entry.delay > 0;
    const normalized = alive ? Math.max(0, Math.min(1, (entry.delay - domainMin) / domainSpan)) : 0;
    const y = alive
      ? padTop + (1 - normalized) * plotHeight
      : baselineY - 2;
    return { x, y, delay: entry.delay, alive, index };
  });

  /** @type {SparkSegment[]} */
  const segments = [];
  /** @type {SparkPoint[]} */
  let currentRun = [];
  const flushRun = () => {
    if (currentRun.length === 0) return;
    const linePath = buildMonotoneLinePath(currentRun);
    const areaPath = currentRun.length >= 2
      ? `${linePath} L ${currentRun[currentRun.length - 1].x.toFixed(1)} ${baselineY.toFixed(1)} L ${currentRun[0].x.toFixed(1)} ${baselineY.toFixed(1)} Z`
      : '';
    segments.push({ linePath, areaPath, points: currentRun });
    currentRun = [];
  };

  for (const point of points) {
    if (point.alive) currentRun.push(point);
    else flushRun();
  }
  flushRun();

  return { width, height, baselineY, minDelay, maxDelay, points, segments };
}

/**
 * Convert sparkline points to an SVG polyline string (kept for compatibility).
 * @param {Sparkline} sparkline
 */
export function sparklinePath(sparkline) {
  return sparkline.points.map((point) => `${point.x.toFixed(1)},${point.y.toFixed(1)}`).join(' ');
}

/**
 * Mean latency across successful probes.
 * @param {DelayEntry[]} history
 */
export function meanDelay(history) {
  const alive = history.filter((entry) => entry.delay > 0);
  if (alive.length === 0) return '-';
  return String(Math.round(alive.reduce((sum, entry) => sum + entry.delay, 0) / alive.length));
}
