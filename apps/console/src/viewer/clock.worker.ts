// The clock of ./clock.ts: it says a timer's number when its time has come. It is a file of its
// own because the page's security rules allow no worker made from text.

const running = new Map<number, ReturnType<typeof setInterval>>();

self.onmessage = (event: MessageEvent<{ id: number; ms: number }>) => {
  const { id, ms } = event.data;
  // The page asks whether this still runs. No timer has that number.
  if (!id) return self.postMessage(0);
  clearInterval(running.get(id));
  running.delete(id);
  // No time: the timer is over.
  if (ms > 0) running.set(id, setInterval(() => self.postMessage(id), ms));
};
// No timer has this number: the page may give its timers over.
self.postMessage(0);
