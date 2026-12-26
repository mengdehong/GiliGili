,
runs AS (
 SELECT s.utid, MAX(s.ts,b.lo) AS lo, MIN(s.ts+s.dur,b.hi) AS hi,
 CASE WHEN t.tid=a.pid THEN 'main' WHEN t.name='RenderThread' THEN 'render_thread'
      WHEN t.name='nsh-images' OR t.name GLOB 'nsh-images-[0-9]*' THEN 'nsh_images'
      ELSE 'other_app_threads' END AS class
 FROM sched s JOIN thread t USING(utid) JOIN app a USING(upid) CROSS JOIN bounds b
 WHERE s.dur > 0 AND s.ts < b.hi AND s.ts+s.dur > b.lo
)
SELECT class, COUNT(DISTINCT utid) AS thread_count, COUNT(*) AS sched_slices,
 SUM(hi-lo)/1e6 AS cpu_ms FROM runs WHERE hi>lo GROUP BY class ORDER BY class;
