-- Where items spend their time, by how they ended: each stage of each journey.
SELECT item.name AS journey, EXTRACT_ARG(item.arg_set_id, 'debug.ending') AS ending,
       stage.name AS stage, COUNT(*) AS n,
       ROUND(PERCENTILE(stage.dur, 50) / 1e6, 2) AS p50_ms,
       ROUND(PERCENTILE(stage.dur, 99) / 1e6, 2) AS p99_ms,
       ROUND(MAX(stage.dur) / 1e6, 2) AS longest_ms
FROM slice AS stage JOIN slice AS item ON stage.parent_id = item.id
WHERE EXTRACT_ARG(item.arg_set_id, 'debug.ending') IS NOT NULL
GROUP BY journey, ending, stage ORDER BY journey, ending, MIN(stage.ts - item.ts);
