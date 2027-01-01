/** 3:07, or 1:02:07 past an hour. */
export function clock(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  const [h, m, s] = [Math.floor(total / 3600), Math.floor(total / 60) % 60, total % 60];
  const two = (n: number) => String(n).padStart(2, "0");
  return h > 0 ? `${h}:${two(m)}:${two(s)}` : `${m}:${two(s)}`;
}

/** 42 min, 3 hr 5 min, 12 days. */
export function span(ms: number): string {
  const minutes = Math.round(ms / 60_000);
  if (minutes < 60) return `${Math.max(1, minutes)} min`;
  const hours = Math.floor(minutes / 60);
  if (hours >= 72) return `${Math.round(hours / 24)} days`;
  return minutes % 60 ? `${hours} hr ${minutes % 60} min` : `${hours} hr`;
}

export function count(n: number, one: string, many = `${one}s`): string {
  return `${n.toLocaleString()} ${n === 1 ? one : many}`;
}

export const unknownArtist = "Unknown artist";

/** FLAC 96 kHz 24-bit */
export function quality(track: { format: string; sampleRate: number | null; bitDepth: number | null }) {
  const rate = track.sampleRate ? ` ${track.sampleRate / 1000} kHz` : "";
  return `${track.format}${rate}${track.bitDepth ? ` ${track.bitDepth}-bit` : ""}`;
}
