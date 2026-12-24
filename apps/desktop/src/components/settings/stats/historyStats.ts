import { z } from "zod";
import type { HistoryStats } from "@/bindings";

export const historyStatsSchema = z.object({
  total_words: z.number().int().nonnegative(),
  transcription_count: z.number().int().nonnegative(),
  recordings_with_duration: z.number().int().nonnegative(),
  recording_seconds: z.number().finite().nonnegative(),
  recorded_wpm: z.number().finite().nonnegative().nullable(),
  this_week_words: z.number().int().nonnegative(),
  previous_week_words: z.number().int().nonnegative(),
  week_over_week_percent: z.number().finite().nullable(),
  weeks: z.array(
    z.object({
      week_start: z.string().regex(/^\d{4}-\d{2}-\d{2}$/),
      words: z.number().int().nonnegative(),
      recording_seconds: z.number().finite().nonnegative(),
      recorded_wpm: z.number().finite().nonnegative().nullable(),
    }),
  ),
});

interface DisplayWeek {
  date: Date;
  weekStart: string;
  words: number;
  recordedWpm: number | null;
}

export function recentWeeks(stats: HistoryStats): DisplayWeek[] {
  const statsByWeek = new Map(
    stats.weeks.map((week) => [week.week_start, week]),
  );
  const now = new Date();
  const monday = new Date(now.getFullYear(), now.getMonth(), now.getDate(), 12);
  monday.setDate(monday.getDate() - ((monday.getDay() + 6) % 7));

  return Array.from({ length: 8 }, (_, index) => {
    const date = new Date(monday);
    date.setDate(date.getDate() - (7 - index) * 7);
    const weekStart = `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(date.getDate()).padStart(2, "0")}`;
    const week = statsByWeek.get(weekStart);

    return {
      date,
      weekStart,
      words: week?.words ?? 0,
      recordedWpm: week?.recorded_wpm ?? null,
    };
  });
}
