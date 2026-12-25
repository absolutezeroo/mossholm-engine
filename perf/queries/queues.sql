-- The length of each queue, over the frames.
SELECT track.name AS queue, COUNT(*) AS samples, ROUND(AVG(value), 1) AS mean,
       PERCENTILE(value, 50) AS p50, PERCENTILE(value, 99) AS p99, MAX(value) AS longest
FROM counter JOIN counter_track AS track ON counter.track_id = track.id
GROUP BY track.name ORDER BY mean DESC;
