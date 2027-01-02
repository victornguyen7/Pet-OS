/** A stretch of one mode, in epoch seconds. Mirrors Labeled in src-tauri/src/rules/labels.rs; its names are left out. */
export type Span = { start: number; end: number; mode: string | null };

/** The whole hours around a day's stretches, and the ones to write down: seven at most. Hours are counted on the
 *  Mac's own clock, so a day on which the clocks change is an hour shorter or longer, and one that goes past
 *  midnight goes on. */
export function axis(spans: Span[]) {
  const at = new Date(Math.min(...spans.map((s) => s.start)) * 1000);
  at.setMinutes(0, 0, 0);
  const end = Math.max(...spans.map((s) => s.end));
  const hours = [at.getTime() / 1000];
  do {
    at.setHours(at.getHours() + 1);
    hours.push(at.getTime() / 1000);
  } while (hours[hours.length - 1] < end);
  const step = [1, 2, 3, 4, 6, 12].find((n) => (hours.length - 1) / n <= 6) ?? 24;
  return { from: hours[0], to: hours[hours.length - 1], hours: hours.filter((h) => new Date(h * 1000).getHours() % step === 0) };
}
