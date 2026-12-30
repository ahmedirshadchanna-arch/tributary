import type { Job } from "./api";
import { percent } from "./format";

export const routeColor = (i: number | null) => `var(--route-${(i ?? 0) % 6})`;

/** The file drawn end to end: every piece sits where its bytes are, in its route's colour. */
export function Lanes({ job, tall }: { job: Job; tall?: boolean }) {
  const total = job.total ?? 0;
  const whole = job.status === "completed" || !job.segments.length || !total;
  const idle = job.status !== "downloading";
  return (
    <div className={`lanes${tall ? " tall" : ""}${idle ? " idle" : ""} is-${job.status}`} role="progressbar"
      aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(percent(job))} aria-label={`${job.filename} progress`}>
      {whole ? (
        <i style={{ left: 0, width: `${percent(job)}%` }} />
      ) : (
        job.segments.map((s) => (
          <i key={s.start} style={{ left: `${(s.start / total) * 100}%`, width: `${((s.pos - s.start) / total) * 100}%`, background: idle ? undefined : routeColor(s.route) }} />
        ))
      )}
    </div>
  );
}
