export function formatPeakDb(peakDb: number): string {
  if (!Number.isFinite(peakDb) || peakDb <= -119.5) {
    return "−∞ dBFS";
  }
  return `${peakDb.toFixed(1)} dBFS`;
}

/** Horizontal peak meter fed by `OutputStatus.peak` (computed on the output thread). */
export function LevelMeter({
  peak,
  peakDb,
  label,
  compact = false,
}: {
  peak: number;
  peakDb: number;
  label: string;
  compact?: boolean;
}) {
  const clamped = Number.isFinite(peak) ? Math.min(1, Math.max(0, peak)) : 0;
  const percent = Math.round(clamped * 100);
  return (
    <div>
      <div
        role="meter"
        aria-label={label}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={percent}
        aria-valuetext={`${percent}% of full scale, ${formatPeakDb(peakDb)}`}
        className={`overflow-hidden rounded-full border border-slate-800 bg-slate-950 ${
          compact ? "h-1.5" : "h-2.5"
        }`}
      >
        <div
          className="h-full rounded-full bg-gradient-to-r from-emerald-500 via-amber-400 to-rose-500 transition-[width] duration-75"
          style={{ width: `${percent}%` }}
        />
      </div>
      {!compact && (
        <div className="mt-1 flex items-center justify-between font-mono text-[11px] text-slate-400">
          <span>{peakDb <= -119.5 ? "silence" : `${(clamped * 100).toFixed(0)}%`}</span>
          <span>{formatPeakDb(peakDb)}</span>
        </div>
      )}
    </div>
  );
}
