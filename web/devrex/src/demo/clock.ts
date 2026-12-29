// The clock of a journey. Held, everything on the page stands still where it is, in the middle of a movement too, and
// goes on from there: what a finger on a film does. Rushed, what has to be waited for is over at once: that is how a
// journey is taken to a part in the middle of it. It stands in for the browser's own while the demo is open.
interface Waiting {
  run: () => void;
  /** When it is due, on this clock. */
  due: number;
  real: number;
}
/** The browser's own, for what goes on while everything else is held. */
export const real = {
  now: performance.now.bind(performance),
  setTimeout: window.setTimeout.bind(window),
  clearTimeout: window.clearTimeout.bind(window),
  frame: window.requestAnimationFrame.bind(window),
  cancel: window.cancelAnimationFrame.bind(window),
};
/** So many times as fast, so that no wait is one. What is really worked out takes as long as it does. */
const RUSH = 60;
/** What this clock said when it was last set, when that was, and how fast it goes since. */
let said = real.now();
let since = said;
/** How fast it goes when nobody hurries. (The tests do not sit through every journey.) */
let pace = 1;
let rate = pace;
let stopped: number | undefined;
let nth = 1_000_000;
const timers = new Map<number, Waiting>();
const frames = new Map<number, FrameRequestCallback>();
const paused = new Set<Animation>();
let watch = 0;
let hurrying = 0;

const now = (): number => stopped ?? said + (real.now() - since) * rate;
/** The time of the journey. */
export const watched = now;
const set = (to: number): void => {
  said = to;
  since = real.now();
};
function arm(id: number): void {
  const timer = timers.get(id);
  if (timer === undefined || stopped !== undefined) return;
  real.clearTimeout(timer.real);
  timer.real = real.setTimeout(
    () => {
      timers.delete(id);
      timer.run();
    },
    Math.max(0, (timer.due - now()) / rate),
  );
}
const armAll = (): void => {
  for (const id of [...timers.keys()]) arm(id);
};
/** What lies over the page is not the page's: the bar, and the sheet a jump is made under. */
const isOver = (a: Animation): boolean =>
  a.effect instanceof KeyframeEffect && a.effect.target?.closest(".demo-layer") != null;
function still(): void {
  for (const a of document.getAnimations())
    if (a.playState === "running" && !isOver(a)) {
      a.pause();
      paused.add(a);
    }
}

/** Everything stands still, or goes on. What the bar of the journey itself does is not held. */
export function hold(is: boolean): void {
  if (is === (stopped !== undefined)) return;
  if (is) {
    stopped = now();
    for (const t of timers.values()) real.clearTimeout(t.real);
    still();
    watch = window.setInterval(still, 30); // (what an answer starts meanwhile stands still as well)
    return;
  }
  window.clearInterval(watch);
  set(stopped ?? now());
  stopped = undefined;
  for (const a of paused) if (a.playState === "paused") a.play();
  paused.clear();
  armAll();
  const late = [...frames];
  frames.clear();
  for (const [id, run] of late) frame(run, id);
}

const finish = (): void => {
  for (const a of document.getAnimations())
    if (!isOver(a) && a.effect?.getComputedTiming().endTime !== Infinity) a.finish();
};
export const paced = (): number => pace;
export function setPace(to: number): void {
  set(now());
  pace = rate = to;
  armAll();
}
export function rush(is: boolean): void {
  if (is === (rate === RUSH)) return;
  set(now());
  rate = is ? RUSH : pace;
  armAll();
  window.clearInterval(hurrying);
  if (!is) return;
  finish();
  hurrying = window.setInterval(finish, 8);
}

function frame(run: FrameRequestCallback, id = ++nth): number {
  if (stopped !== undefined) frames.set(id, run);
  else
    real.frame(() => {
      if (stopped !== undefined) frames.set(id, run);
      else run(now());
    });
  return id;
}

/** Puts this clock in the place of the browser's, for as long as the page is open. */
export function wind(): void {
  const day = Date.now() - now();
  Date.now = () => Math.round(day + now());
  performance.now = now;
  Object.assign(window, {
    setTimeout: (run: (...a: unknown[]) => void, ms = 0, ...a: unknown[]): number => {
      const id = ++nth;
      timers.set(id, {
        run: () => {
          run(...a);
        },
        due: now() + ms,
        real: 0,
      });
      arm(id);
      return id;
    },
    clearTimeout: (id: number): void => {
      const timer = timers.get(id);
      real.clearTimeout(timer?.real ?? id);
      timers.delete(id);
    },
    requestAnimationFrame: (run: FrameRequestCallback): number => frame(run),
    cancelAnimationFrame: (id: number): void => {
      frames.delete(id);
      real.cancel(id);
    },
  });
}
