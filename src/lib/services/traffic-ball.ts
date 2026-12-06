import { LogicalSize, PhysicalPosition } from '@tauri-apps/api/dpi';
import { emit, emitTo, listen } from '@tauri-apps/api/event';
import {
  availableMonitors,
  currentMonitor,
  getAllWindows,
  getCurrentWindow,
  type Monitor,
  type Window,
} from '@tauri-apps/api/window';

const MAIN_WINDOW_LABEL = 'main';
const TRAFFIC_BALL_LABEL = 'traffic-ball';
const TRAFFIC_BALL_SIZE_LOGICAL = 54;
const LEGACY_DEFAULT_SIZE_LOGICAL = 128;
export const TRAFFIC_BALL_MIN_SIZE_LOGICAL = 48;
export const TRAFFIC_BALL_MAX_SIZE_LOGICAL = 256;
const TRAFFIC_BALL_MARGIN_LOGICAL = 14;
const TRAFFIC_BALL_SNAP_GAP_LOGICAL = 6;
const TRAFFIC_BALL_SNAP_THRESHOLD_LOGICAL = 48;
const TRAFFIC_BALL_CREATE_TIMEOUT_MS = 4_000;
const TRAFFIC_BALL_SIZE_STORAGE_KEY = 'znet.traffic-ball.size';
const TRAFFIC_BALL_SIZE_CUSTOM_KEY = 'znet.traffic-ball.size.custom';
const TRAFFIC_BALL_POSITION_STORAGE_KEY = 'znet.traffic-ball.position';
const TRAFFIC_BALL_POSITION_EVENT = 'traffic-ball:position';
export const TRAFFIC_BALL_SIZE_EVENT = 'traffic-ball:size';
const TRAFFIC_BALL_CREATE_REQUEST_EVENT = 'traffic-ball:create-request';
const TRAFFIC_BALL_READY_EVENT = 'traffic-ball:ready';
export const TRAFFIC_BALL_SHOWN_EVENT = 'traffic-ball:shown';
export const TRAFFIC_BALL_HIDDEN_EVENT = 'traffic-ball:hidden';
export const TRAFFIC_BALL_RUNTIME_CHANGED_EVENT = 'traffic-ball:runtime-changed';
const TRAFFIC_BALL_SIZE_STEPS = [48, 54, 64, 72, 80, 96, 112, 128, 160, 192, 224, 256] as const;

type SavedPosition = { x: number; y: number };
type SavedSize = { size: number };
type TrafficBallReady = { ok: boolean; error?: string };

let savedPosition: SavedPosition | null = null;
let savedSize: number | null = null;
let positionListenerInstalled = false;
let showTransition: Promise<void> | null = null;

function loadSavedPosition(): SavedPosition | null {
  if (savedPosition != null) return savedPosition;
  if (typeof localStorage === 'undefined') return null;
  try {
    const raw = localStorage.getItem(TRAFFIC_BALL_POSITION_STORAGE_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as Partial<SavedPosition>;
    if (!Number.isFinite(parsed?.x) || !Number.isFinite(parsed?.y)) return null;
    savedPosition = { x: Math.round(parsed.x!), y: Math.round(parsed.y!) };
    return savedPosition;
  } catch {
    return null;
  }
}

function persistSavedPosition(position: SavedPosition) {
  savedPosition = { x: Math.round(position.x), y: Math.round(position.y) };
  if (typeof localStorage !== 'undefined') {
    try {
      localStorage.setItem(TRAFFIC_BALL_POSITION_STORAGE_KEY, JSON.stringify(savedPosition));
    } catch {
      // Ignore storage quota / privacy mode errors.
    }
  }
}

function loadSavedSize(): number | null {
  if (savedSize != null) return savedSize;
  if (typeof localStorage === 'undefined') return null;
  const parsed = Number(localStorage.getItem(TRAFFIC_BALL_SIZE_STORAGE_KEY));
  if (!Number.isFinite(parsed) || parsed <= 0) return null;
  const clamped = clampTrafficBallSize(parsed);
  const isCustom = localStorage.getItem(TRAFFIC_BALL_SIZE_CUSTOM_KEY) === '1';
  if (!isCustom && clamped === LEGACY_DEFAULT_SIZE_LOGICAL) {
    return null;
  }
  savedSize = clamped;
  return savedSize;
}

function persistSavedSize(size: number, explicit = true) {
  savedSize = clampTrafficBallSize(size);
  if (typeof localStorage !== 'undefined') {
    try {
      localStorage.setItem(TRAFFIC_BALL_SIZE_STORAGE_KEY, String(savedSize));
      if (explicit) {
        localStorage.setItem(TRAFFIC_BALL_SIZE_CUSTOM_KEY, '1');
      }
    } catch {
      // Ignore storage quota / privacy mode errors.
    }
  }
}

async function getWindowByLabel(label: string): Promise<Window | null> {
  const windows = await getAllWindows();
  return windows.find((window) => window.label === label) ?? null;
}

async function requestTrafficBallWindow(): Promise<Window> {
  const existing = await getWindowByLabel(TRAFFIC_BALL_LABEL);
  if (existing) return existing;

  await new Promise<void>((resolve, reject) => {
    let settled = false;
    let unlisten: (() => void) | null = null;
    const timer = window.setTimeout(() => {
      if (settled) return;
      settled = true;
      unlisten?.();
      reject(new Error('traffic-ball window creation timed out'));
    }, TRAFFIC_BALL_CREATE_TIMEOUT_MS);

    const settle = (callback: () => void) => {
      if (settled) return;
      settled = true;
      window.clearTimeout(timer);
      unlisten?.();
      callback();
    };

    void listen<TrafficBallReady>(TRAFFIC_BALL_READY_EVENT, (event) => {
      if (event.payload?.ok) settle(() => resolve());
      else settle(() => reject(new Error(event.payload?.error ?? 'traffic-ball window creation failed')));
    }).then((dispose) => {
      if (settled) {
        dispose();
        return;
      }
      unlisten = dispose;
      return emit(TRAFFIC_BALL_CREATE_REQUEST_EVENT);
    }).catch((error) => {
      settle(() => reject(error));
    });
  });

  const created = await getWindowByLabel(TRAFFIC_BALL_LABEL);
  if (!created) throw new Error('traffic-ball window was not registered after creation');
  return created;
}

async function ensurePositionListener(): Promise<void> {
  if (positionListenerInstalled || getCurrentWindow().label !== MAIN_WINDOW_LABEL) return;
  positionListenerInstalled = true;
  try {
    loadSavedSize();
    loadSavedPosition();
    await Promise.all([
      listen<SavedPosition>(TRAFFIC_BALL_POSITION_EVENT, (event) => {
        if (Number.isFinite(event.payload?.x) && Number.isFinite(event.payload?.y)) {
          persistSavedPosition({ x: event.payload.x, y: event.payload.y });
        }
      }),
      listen<SavedSize>(TRAFFIC_BALL_SIZE_EVENT, (event) => {
        if (!Number.isFinite(event.payload?.size)) return;
        persistSavedSize(event.payload.size);
      }),
    ]);
  } catch {
    positionListenerInstalled = false;
  }
}

export function clampTrafficBallSize(size: number): number {
  return Math.max(
    TRAFFIC_BALL_MIN_SIZE_LOGICAL,
    Math.min(TRAFFIC_BALL_MAX_SIZE_LOGICAL, Math.round(size)),
  );
}

async function rememberSize(ball: Window): Promise<void> {
  if (savedSize == null) return;
  try {
    const [size, scale] = await Promise.all([ball.innerSize(), ball.scaleFactor()]);
    const logicalSize = clampTrafficBallSize(Math.min(size.width, size.height) / scale);
    persistSavedSize(logicalSize, true);
    await emitTo(MAIN_WINDOW_LABEL, TRAFFIC_BALL_SIZE_EVENT, { size: logicalSize } satisfies SavedSize);
  } catch {
    // Size persistence is best-effort, just like position persistence.
  }
}

export async function stepTrafficBallSize(
  direction: -1 | 1,
  ball: Window = getCurrentWindow(),
): Promise<number> {
  const [physicalSize, scale] = await Promise.all([ball.innerSize(), ball.scaleFactor()]);
  const current = clampTrafficBallSize(
    Math.min(physicalSize.width, physicalSize.height) / scale,
  );
  const target = direction < 0
    ? [...TRAFFIC_BALL_SIZE_STEPS].reverse().find((size) => size < current) ?? TRAFFIC_BALL_MIN_SIZE_LOGICAL
    : TRAFFIC_BALL_SIZE_STEPS.find((size) => size > current) ?? TRAFFIC_BALL_MAX_SIZE_LOGICAL;

  await ball.setSize(new LogicalSize(target, target));
  persistSavedSize(target);
  await emitTo(MAIN_WINDOW_LABEL, TRAFFIC_BALL_SIZE_EVENT, { size: target } satisfies SavedSize)
    .catch(() => {});
  await snapTrafficBallToEdge(ball);
  return target;
}

async function rememberPosition(ball: Window): Promise<void> {
  try {
    const position = await ball.outerPosition();
    persistSavedPosition({ x: position.x, y: position.y });
    await emitTo(MAIN_WINDOW_LABEL, TRAFFIC_BALL_POSITION_EVENT, {
      x: position.x,
      y: position.y,
    } satisfies SavedPosition);
  } catch {
    // Position persistence is a convenience and must never block restore.
  }
}

async function findMonitorForPhysicalPoint(x: number, y: number): Promise<Monitor | null> {
  try {
    const monitors = await availableMonitors();
    return monitors.find((monitor) => {
      const left = monitor.position.x;
      const top = monitor.position.y;
      const right = left + monitor.size.width;
      const bottom = top + monitor.size.height;
      return x >= left && x < right && y >= top && y < bottom;
    }) ?? null;
  } catch {
    return null;
  }
}

async function resolveTrafficBallPosition(sizeLogical: number): Promise<PhysicalPosition> {
  const remembered = loadSavedPosition();
  const savedMonitor = remembered
    ? await findMonitorForPhysicalPoint(remembered.x + 1, remembered.y + 1)
    : null;
  const monitor = savedMonitor ?? await currentMonitor();

  if (!monitor) {
    return new PhysicalPosition(remembered?.x ?? 24, remembered?.y ?? 24);
  }

  const size = Math.round(sizeLogical * monitor.scaleFactor);
  const workArea = monitor.workArea;

  if (remembered && savedMonitor) {
    const snapGap = Math.round(TRAFFIC_BALL_SNAP_GAP_LOGICAL * monitor.scaleFactor);
    const minX = workArea.position.x + snapGap;
    const minY = workArea.position.y + snapGap;
    const maxX = Math.max(minX, workArea.position.x + workArea.size.width - size - snapGap);
    const maxY = Math.max(minY, workArea.position.y + workArea.size.height - size - snapGap);
    return new PhysicalPosition(
      Math.max(minX, Math.min(maxX, remembered.x)),
      Math.max(minY, Math.min(maxY, remembered.y)),
    );
  }

  const margin = Math.round(TRAFFIC_BALL_MARGIN_LOGICAL * monitor.scaleFactor);
  const minX = workArea.position.x + margin;
  const minY = workArea.position.y + margin;
  const maxX = Math.max(minX, workArea.position.x + workArea.size.width - size - margin);
  const maxY = Math.max(minY, workArea.position.y + workArea.size.height - size - margin);
  return new PhysicalPosition(maxX, maxY);
}

async function performShowTrafficBall(mainWindow: Window): Promise<void> {
  try {
    await ensurePositionListener();
    const ball = await requestTrafficBallWindow();
    const size = clampTrafficBallSize(loadSavedSize() ?? TRAFFIC_BALL_SIZE_LOGICAL);

    // Re-assert a square inner viewport before every show. The window config
    // declares 54x54, while this also protects against desktop/window-manager
    // client-size restoration differences after native creation.
    await ball.setSize(new LogicalSize(size, size));

    const position = await resolveTrafficBallPosition(size);
    await ball.setPosition(position);
    await ball.show();
    await emitTo(TRAFFIC_BALL_LABEL, TRAFFIC_BALL_SHOWN_EVENT);
    await mainWindow.hide();
  } catch (error) {
    console.error('failed to show traffic ball', error);
    // Preserve a usable fallback if the floating window cannot be created on
    // a platform: keep main usable and fall back to normal minimization.
    await mainWindow.show().catch(() => {});
    await mainWindow.minimize().catch(() => {});
  }
}

export function showTrafficBall(mainWindow: Window = getCurrentWindow()): Promise<void> {
  if (showTransition) return showTransition;
  const transition = performShowTrafficBall(mainWindow).finally(() => {
    if (showTransition === transition) showTransition = null;
  });
  showTransition = transition;
  return transition;
}

export async function snapTrafficBallToEdge(
  ball: Window = getCurrentWindow(),
  position?: PhysicalPosition,
): Promise<void> {
  try {
    const current = position ?? await ball.outerPosition();
    const outerSize = await ball.outerSize();
    const centerX = current.x + outerSize.width / 2;
    const centerY = current.y + outerSize.height / 2;
    const monitor = await findMonitorForPhysicalPoint(centerX, centerY)
      ?? await currentMonitor();
    if (!monitor) return;

    const scale = monitor.scaleFactor;
    const gap = Math.round(TRAFFIC_BALL_SNAP_GAP_LOGICAL * scale);
    const threshold = Math.round(TRAFFIC_BALL_SNAP_THRESHOLD_LOGICAL * scale);
    const workArea = monitor.workArea;
    const workLeft = workArea.position.x;
    const workTop = workArea.position.y;
    const workRight = workLeft + workArea.size.width;
    const workBottom = workTop + workArea.size.height;

    const leftX = workLeft + gap;
    const rightX = Math.max(leftX, workRight - outerSize.width - gap);
    const minY = workTop + gap;
    const maxY = Math.max(minY, workBottom - outerSize.height - gap);

    const leftGap = current.x - workLeft;
    const rightGap = workRight - (current.x + outerSize.width);
    const nearLeft = leftGap <= threshold;
    const nearRight = rightGap <= threshold;

    let targetX: number;
    if (nearLeft || nearRight) {
      targetX = nearLeft && nearRight
        ? (leftGap <= rightGap ? leftX : rightX)
        : nearLeft ? leftX : rightX;
    } else {
      targetX = Math.max(leftX, Math.min(rightX, current.x));
    }
    const targetY = Math.max(minY, Math.min(maxY, current.y));

    if (Math.abs(targetX - current.x) < 1 && Math.abs(targetY - current.y) < 1) {
      persistSavedPosition({ x: current.x, y: current.y });
      await emitTo(MAIN_WINDOW_LABEL, TRAFFIC_BALL_POSITION_EVENT, {
        x: current.x,
        y: current.y,
      } satisfies SavedPosition).catch(() => {});
      return;
    }
    await ball.setPosition(new PhysicalPosition(targetX, targetY));
    persistSavedPosition({ x: targetX, y: targetY });
    await emitTo(MAIN_WINDOW_LABEL, TRAFFIC_BALL_POSITION_EVENT, {
      x: targetX,
      y: targetY,
    } satisfies SavedPosition).catch(() => {});
  } catch {
    // Window managers vary in positioning support; dragging must remain usable
    // even when edge snapping is unavailable.
  }
}

export async function hideTrafficBall(): Promise<void> {
  const ball = await getWindowByLabel(TRAFFIC_BALL_LABEL);
  if (!ball) return;
  const visible = await ball.isVisible().catch(() => false);
  if (!visible) return;
  await rememberPosition(ball);
  await rememberSize(ball);
  await emitTo(TRAFFIC_BALL_LABEL, TRAFFIC_BALL_HIDDEN_EVENT).catch(() => {});
  await ball.hide().catch(() => {});
}

export async function restoreMainWindow(): Promise<void> {
  const main = await getWindowByLabel(MAIN_WINDOW_LABEL);
  const ball = await getWindowByLabel(TRAFFIC_BALL_LABEL);

  if (ball) {
    await rememberPosition(ball);
    await rememberSize(ball);
  }
  if (main) {
    await main.show();
    await main.setFocus().catch(() => {});
  }
  if (ball) {
    await emitTo(TRAFFIC_BALL_LABEL, TRAFFIC_BALL_HIDDEN_EVENT).catch(() => {});
    await ball.hide().catch(() => {});
  }
}
