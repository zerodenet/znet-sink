/**
 * Shared foreground observation recovery coordinator.
 *
 * Unifies recovery across:
 * - `visibilitychange` (minimized / app hide / tab return)
 * - `window.focus` (macOS Stage Manager / desktop window activation where
 *   `visibilityState` may remain `visible`)
 * - wall-clock jumps while visible (OS sleep / wake)
 *
 * Rapid bursts (`visibilitychange` + `focus`) coalesce into a single in-flight
 * readback pass without creating duplicate queries or event subscriptions.
 */

export type ForegroundRecoveryReason = 'visibility' | 'focus' | 'wake' | 'manual';

export interface ForegroundRecoveryOptions {
  /** Return true when observations are stale enough to warrant a readback. */
  shouldRecover: (reason: ForegroundRecoveryReason, now: number) => boolean;
  /** Execute the bounded readback pass (runtime state, traffic, digest, etc.). */
  recover: (reason: ForegroundRecoveryReason) => Promise<void>;
  /** Optional clock provider (defaults to `Date.now`). */
  now?: () => number;
  /** Minimum interval between completed automatic recoveries (default 1500ms). */
  minCooldownMs?: number;
  /** Interval for wake-jump heartbeat check (default 10000ms). */
  wakeCheckIntervalMs?: number;
  /** Wall-clock gap that indicates system sleep/wake (default 25000ms). */
  wakeJumpThresholdMs?: number;
}

export class ForegroundRecovery {
  private active = false;
  private inFlight: Promise<void> | null = null;
  private lastCompletedAt = 0;
  private wakeTimer: ReturnType<typeof setInterval> | null = null;
  private lastTickAt = 0;
  private listeners = new Set<(reason: ForegroundRecoveryReason) => void>();

  private readonly options: ForegroundRecoveryOptions;
  private readonly now: () => number;
  private readonly minCooldownMs: number;
  private readonly wakeCheckIntervalMs: number;
  private readonly wakeJumpThresholdMs: number;

  constructor(options: ForegroundRecoveryOptions) {
    this.options = options;
    this.now = options.now ?? (() => Date.now());
    this.minCooldownMs = options.minCooldownMs ?? 1_500;
    this.wakeCheckIntervalMs = options.wakeCheckIntervalMs ?? 10_000;
    this.wakeJumpThresholdMs = options.wakeJumpThresholdMs ?? 25_000;
  }

  private isVisible(): boolean {
    return typeof document === 'undefined' || document.visibilityState !== 'hidden';
  }

  private onVisibilityChange = () => {
    if (!this.active || !this.isVisible()) return;
    void this.trigger('visibility');
  };

  private onFocus = () => {
    if (!this.active || !this.isVisible()) return;
    void this.trigger('focus');
  };

  private onWakeCheck = () => {
    const current = this.now();
    const elapsed = this.lastTickAt > 0 ? current - this.lastTickAt : 0;
    this.lastTickAt = current;
    if (!this.active || !this.isVisible()) return;
    if (elapsed >= this.wakeJumpThresholdMs) {
      void this.trigger('wake');
    }
  };

  start() {
    if (this.active) return;
    this.active = true;
    this.lastTickAt = this.now();
    if (typeof document !== 'undefined') {
      document.addEventListener('visibilitychange', this.onVisibilityChange);
    }
    if (typeof window !== 'undefined') {
      window.addEventListener('focus', this.onFocus);
    }
    if (this.wakeCheckIntervalMs > 0) {
      this.wakeTimer = setInterval(this.onWakeCheck, this.wakeCheckIntervalMs);
      if (typeof this.wakeTimer === 'object' && this.wakeTimer && 'unref' in this.wakeTimer) {
        (this.wakeTimer as { unref?: () => void }).unref?.();
      }
    }
  }

  stop() {
    this.active = false;
    if (typeof document !== 'undefined') {
      document.removeEventListener('visibilitychange', this.onVisibilityChange);
    }
    if (typeof window !== 'undefined') {
      window.removeEventListener('focus', this.onFocus);
    }
    if (this.wakeTimer !== null) {
      clearInterval(this.wakeTimer);
      this.wakeTimer = null;
    }
    this.lastTickAt = 0;
  }

  onSettled(listener: (reason: ForegroundRecoveryReason) => void): () => void {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  get isRecovering(): boolean {
    return this.inFlight !== null;
  }

  trigger(reason: ForegroundRecoveryReason = 'manual'): Promise<void> {
    if (this.inFlight) return this.inFlight;
    if (!this.active && reason !== 'manual') return Promise.resolve();

    const current = this.now();
    if (
      reason !== 'wake'
      && reason !== 'manual'
      && this.lastCompletedAt > 0
      && current - this.lastCompletedAt < this.minCooldownMs
    ) {
      return Promise.resolve();
    }

    if (!this.options.shouldRecover(reason, current)) {
      this.notifySettled(reason);
      return Promise.resolve();
    }

    const run = this.options
      .recover(reason)
      .catch(() => {})
      .finally(() => {
        if (this.inFlight === run) {
          this.inFlight = null;
          this.lastCompletedAt = this.now();
        }
        this.notifySettled(reason);
      });
    this.inFlight = run;
    return run;
  }

  private notifySettled(reason: ForegroundRecoveryReason) {
    for (const listener of this.listeners) {
      try {
        listener(reason);
      } catch {
        // Listener errors must never disrupt recovery lifecycle.
      }
    }
  }
}
