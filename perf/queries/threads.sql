-- How much of the capture each thread spent inside a scope (not the same as on a core).
SELECT thread.name AS thread, COUNT(*) AS scopes, ROUND(SUM(dur) / 1e6, 1) AS inside_ms,
       ROUND(100.0 * SUM(dur) / (trace_end() - trace_start()), 1) AS percent
FROM slice
JOIN thread_track ON slice.track_id = thread_track.id
JOIN thread USING (utid)
WHERE depth = 0 AND dur > 0
GROUP BY utid ORDER BY inside_ms DESC;
