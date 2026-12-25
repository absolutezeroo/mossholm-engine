-- Time per scope: how often, in all, and its longest.
SELECT slice.name, COUNT(*) AS n, ROUND(SUM(dur) / 1e6, 1) AS total_ms,
       ROUND(PERCENTILE(dur, 50) / 1e6, 3) AS p50_ms,
       ROUND(PERCENTILE(dur, 99) / 1e6, 3) AS p99_ms,
       ROUND(MAX(dur) / 1e6, 3) AS longest_ms
FROM slice JOIN thread_track ON slice.track_id = thread_track.id
WHERE dur > 0
GROUP BY slice.name ORDER BY total_ms DESC LIMIT 30;
