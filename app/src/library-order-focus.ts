const FOCUS_EVENT = {
  enter: 'focusin',
  leave: 'focusout',
  pointer: 'pointerdown',
  blur: 'blur',
} as const;

/** Owns actual launch focus through keyed DOM moves, relinquishing it on deliberate user changes or teardown. */
export class LibraryOrderFocus {
  private target: HTMLElement | null = null;
  private visible = false;
  private frame: number | null = null;
  private available: () => boolean;

  /** @param available Latest backend-derived permission to restore library focus. */
  constructor(available: () => boolean) {
    this.available = available;
  }

  /** @param target Actual focused control at gesture acceptance. @param visible Whether keyboard completion should reveal it. @returns Nothing; unfocused controls never acquire recovery ownership. */
  claim(target: HTMLElement, visible: boolean): void {
    this.release();
    if (document.activeElement !== target) return;
    this.target = target;
    this.visible = visible;
    document.addEventListener(FOCUS_EVENT.enter, this.entered);
    document.addEventListener(FOCUS_EVENT.leave, this.left);
    document.addEventListener(FOCUS_EVENT.pointer, this.pointed, true);
    window.addEventListener(FOCUS_EVENT.blur, this.release);
  }

  /** @param event New focus target. @returns Nothing; another control permanently takes ownership. */
  private entered = (event: FocusEvent): void => {
    if (event.target !== this.target) this.release();
  };

  /** @param event Departing control. @returns Nothing; distinguishes intentional blur from a DOM move repaired during React layout. */
  private left = (event: FocusEvent): void => {
    const target = this.target;
    if (event.target !== target) return;
    queueMicrotask(
      /** Checks after React layout has repaired any keyed DOM-move blur. */ () => {
        if (this.target === target && document.activeElement !== target)
          this.release();
      },
    );
  };

  /** @param event A later deliberate pointer press. @returns Nothing; presses outside the focused control relinquish recovery, including blank space. */
  private pointed = (event: PointerEvent): void => {
    if (!(event.target instanceof Node) || !this.target?.contains(event.target))
      this.release();
  };

  /** Repairs DOM-move blur during layout without scrolling; native foreground or user focus changes always win. */
  restore(): void {
    const target = this.target;
    if (!target || !target.isConnected || !document.hasFocus()) {
      this.release();
      return;
    }
    if (!this.available()) return;
    if (
      document.activeElement !== target &&
      document.activeElement !== document.body
    ) {
      this.release();
      return;
    }
    target.focus({ preventScroll: true });
  }

  /** Finishes after the host's final React commit, revealing only keyboard-moved focus and releasing all listeners/frames. */
  finish(): void {
    if (!this.target) return;
    this.frame = requestAnimationFrame(
      /** Restores once after pending metadata renders; a user focus change cancels this frame. */ () => {
        this.frame = null;
        this.restore();
        if (this.visible && this.available())
          this.target?.scrollIntoView({ block: 'nearest' });
        this.release();
      },
    );
  }

  /** Releases focus ownership, subscriptions, and any pending completion frame; safe during disposal or repeated cancellation. */
  release = (): void => {
    this.target = null;
    if (this.frame !== null) cancelAnimationFrame(this.frame);
    this.frame = null;
    document.removeEventListener(FOCUS_EVENT.enter, this.entered);
    document.removeEventListener(FOCUS_EVENT.leave, this.left);
    document.removeEventListener(FOCUS_EVENT.pointer, this.pointed, true);
    window.removeEventListener(FOCUS_EVENT.blur, this.release);
  };
}
