SELECT MAX(0,hi-lo)/1e9 AS window_s, (SELECT COUNT(*) FROM app) AS process_count,
 (SELECT COUNT(*) FROM sched s CROSS JOIN bounds b WHERE s.ts < b.hi AND s.ts+s.dur > b.lo AND s.dur>0) > 0 AS sched_present
FROM bounds;
