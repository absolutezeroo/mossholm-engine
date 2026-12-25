-- The 10 longest frames, and what ran during each, on every thread.
WITH frames AS (
    SELECT id, ts, dur FROM slice WHERE name = 'client frame' ORDER BY dur DESC LIMIT 10
)
SELECT ROUND((frames.ts - trace_start()) / 1e9, 2) AS at_s,
       ROUND(frames.dur / 1e6, 2) AS frame_ms, slice.name,
       COUNT(*) AS n,
       ROUND(SUM(MIN(slice.ts + slice.dur, frames.ts + frames.dur)
                 - MAX(slice.ts, frames.ts)) / 1e6, 2) AS inside_ms
FROM frames
JOIN slice ON slice.ts < frames.ts + frames.dur AND slice.ts + slice.dur > frames.ts
LEFT JOIN thread_track ON slice.track_id = thread_track.id
WHERE slice.dur > 0
  AND (thread_track.id IS NOT NULL OR slice.name GLOB 'frame.*')
GROUP BY frames.id, slice.name
ORDER BY frame_ms DESC, inside_ms DESC;
