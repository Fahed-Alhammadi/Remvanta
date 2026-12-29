// Timers for what a session must do in the background, too. A browser runs the timers of a
// hidden page as rarely as once a minute, but not those of a worker. Without a worker, and until
// it has spoken, the page's own timers do the work.

interface Timer { ms: number; once: boolean; call: () => void; own?: ReturnType<typeof setInterval> }

const timers = new Map<number, Timer>();
let last = 0;
let worker: Worker | undefined;
/** The worker runs the timers. */
let ready = false;
/** It broke, went silent, or cannot be made. It is not tried again on this page. */
let broken = false;
/** The worker is asked so often whether it still lives, and has until the next time to answer. */
const LOOK = 5000;
let looking: ReturnType<typeof setInterval> | undefined;
let answered = true;

/** Calls again and again. Gives what stops it. */
export const every = (ms: number, call: () => void) => add({ ms, once: false, call });
/** Calls once. Gives what stops it before. */
export const after = (ms: number, call: () => void) => add({ ms, once: true, call });
export const wait = (ms: number) => new Promise<void>((resolve) => { after(ms, resolve); });

function add(timer: Timer): () => void {
  const id = ++last;
  timers.set(id, timer);
  if (!worker && !broken && typeof Worker !== "undefined") begin();
  run(id, timer);
  return () => stop(id);
}

function begin() {
  try {
    worker = new Worker(new URL("./clock.worker.ts", import.meta.url), { type: "module" });
  } catch {
    broken = true;
    return;
  }
  worker.onmessage = (event: MessageEvent<number>) => {
    if (event.data) return rang(event.data);
    answered = true;
    if (ready) return;
    ready = true;
    looking = setInterval(look, LOOK);
    for (const [id, timer] of timers) { clearInterval(timer.own); run(id, timer); }
  };
  worker.onerror = takeOver;
}

function look() {
  if (!answered) return takeOver();
  answered = false;
  worker?.postMessage({ id: 0, ms: 0 });
}

/** From now on the page's own timers do the work. The worker must not ring any more. */
function takeOver() {
  broken = true;
  clearInterval(looking);
  if (worker) worker.onmessage = worker.onerror = null;
  worker?.terminate();
  worker = undefined;
  if (!ready) return;
  ready = false;
  for (const [id, timer] of timers) run(id, timer);
}

function run(id: number, timer: Timer) {
  // Never none at all: that is the word for stopping.
  if (ready) worker?.postMessage({ id, ms: Math.max(1, timer.ms) });
  else timer.own = setInterval(() => rang(id), timer.ms);
}

function rang(id: number) {
  const timer = timers.get(id);
  if (timer?.once) stop(id);
  timer?.call();
}

function stop(id: number) {
  const timer = timers.get(id);
  if (!timer) return;
  timers.delete(id);
  clearInterval(timer.own);
  if (ready) worker?.postMessage({ id, ms: 0 });
}
