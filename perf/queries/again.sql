-- The items that went through the same journey the most times, and why.
SELECT name AS journey, EXTRACT_ARG(arg_set_id, 'debug.item') AS item, COUNT(*) AS n,
       GROUP_CONCAT(DISTINCT EXTRACT_ARG(arg_set_id, 'debug.reason')) AS reasons,
       GROUP_CONCAT(DISTINCT EXTRACT_ARG(arg_set_id, 'debug.ending')) AS endings
FROM slice
WHERE EXTRACT_ARG(arg_set_id, 'debug.ending') IS NOT NULL
GROUP BY journey, item HAVING n > 1 ORDER BY n DESC LIMIT 30;
