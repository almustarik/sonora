import { expect, test } from "vitest";
import { scale } from "../components/TunerDial";
import { clock, count, quality, span } from "./format";

test("times", () => {
  expect(clock(0)).toBe("0:00");
  expect(clock(187_900)).toBe("3:07");
  expect(clock(3_727_000)).toBe("1:02:07");
  expect(span(20_000)).toBe("1 min");
  expect(span(11_100_000)).toBe("3 hr 5 min");
  expect(span(7_200_000)).toBe("2 hr");
  expect(span(12 * 86_400_000)).toBe("12 days");
});

test("counts and quality", () => {
  expect(count(1, "track")).toBe("1 track");
  expect(count(0, "track")).toBe("0 tracks");
  expect(quality({ format: "FLAC", sampleRate: 96000, bitDepth: 24 })).toBe("FLAC 96 kHz 24-bit");
  expect(quality({ format: "MP3", sampleRate: null, bitDepth: null })).toBe("MP3");
});

test("the dial's scale stays readable from a jingle to an audiobook", () => {
  for (const seconds of [4, 61, 240, 1_500, 36_000]) {
    const width = 560;
    const ticks = scale(seconds * 1000, width);
    expect(ticks.length).toBeGreaterThan(1);
    const gap = (ticks[1]!.at - ticks[0]!.at) * width;
    expect(gap).toBeGreaterThanOrEqual(7);
    const labels = ticks.filter((t) => t.label).map((t) => t.at * width);
    labels.slice(1).forEach((x, i) => expect(x - labels[i]!).toBeGreaterThanOrEqual(40));
  }
  expect(scale(0, 500)).toEqual([]);
});
