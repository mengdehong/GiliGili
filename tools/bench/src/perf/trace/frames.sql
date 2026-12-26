,
expected AS (
 SELECT upid, surface_frame_token, layer_name, MAX(ts+dur) AS deadline, COUNT(*) AS matches
 FROM expected_frame_timeline_slice WHERE dur >= 0 AND upid IN (SELECT upid FROM app)
 GROUP BY upid, surface_frame_token, layer_name
), display AS (
 SELECT display_frame_token, MIN(ts+dur) AS presented, COUNT(DISTINCT ts+dur) AS endpoints
 FROM actual_frame_timeline_slice WHERE dur >= 0 AND (surface_frame_token IS NULL OR surface_frame_token = 0)
 AND upid IN (SELECT upid FROM process WHERE name IN ('/system/bin/surfaceflinger', 'surfaceflinger'))
 GROUP BY display_frame_token
), frames AS (
 SELECT a.upid, a.layer_name, a.surface_frame_token, a.ts, a.dur, a.on_time_finish, a.jank_type, a.present_type,
 CASE WHEN INSTR(a.layer_name, 'io.github.giligili/com.longbridge.nsh.MainActivity') > 0
           AND INSTR(a.layer_name, 'SurfaceView') > 0 THEN 'video_surface_candidate'
      WHEN INSTR(a.layer_name, 'io.github.giligili/com.longbridge.nsh.MainActivity') > 0
           AND INSTR(a.layer_name, 'SurfaceView') = 0 THEN 'main_window_candidate'
      ELSE 'other_app_surface' END AS class,
 CASE WHEN e.matches = 1 THEN e.deadline END AS deadline,
 CASE WHEN d.endpoints = 1 AND d.presented >= b.lo AND d.presented < b.hi
           AND a.present_type IN ('On-time Present', 'Late Present', 'Early Present') THEN d.presented END AS presented
 FROM actual_frame_timeline_slice a JOIN app USING(upid) CROSS JOIN bounds b
 LEFT JOIN expected e ON e.upid=a.upid AND e.surface_frame_token=a.surface_frame_token AND e.layer_name IS a.layer_name
 LEFT JOIN display d ON d.display_frame_token=a.display_frame_token
 WHERE a.surface_frame_token > 0 AND a.dur >= 0 AND a.ts >= b.lo AND a.ts+a.dur <= b.hi
), unique_presents AS (
 SELECT DISTINCT class, upid, layer_name, presented FROM frames WHERE presented IS NOT NULL
), intervals AS (
 SELECT class, presented - LAG(presented) OVER (PARTITION BY upid, layer_name ORDER BY presented) AS delta
 FROM unique_presents
), interval_stats AS (
 SELECT class, COUNT(delta) AS interval_count, AVG(delta)/1e6 AS present_interval_avg_ms,
 MIN(delta)/1e6 AS present_interval_min_ms, MAX(delta)/1e6 AS present_interval_max_ms
 FROM intervals WHERE delta > 0 GROUP BY class
)
SELECT f.class, COUNT(*) AS frame_rows, COUNT(DISTINCT f.upid) AS process_count,
 COUNT(DISTINCT f.layer_name) AS layer_count,
 SUM(f.deadline IS NOT NULL) AS expected_matched_frames,
 SUM(CASE WHEN f.deadline IS NOT NULL AND f.ts+f.dur > f.deadline THEN 1 ELSE 0 END) AS deadline_exceeded_frames,
 SUM(CASE WHEN f.on_time_finish = 0 THEN 1 ELSE 0 END) AS finish_late_frames,
 SUM(f.on_time_finish IN (0,1)) AS finish_classified_frames,
 SUM(CASE WHEN f.jank_type IS NOT NULL AND f.jank_type != '' AND f.jank_type != 'None' THEN 1 ELSE 0 END) AS jank_frames,
 SUM(f.jank_type IS NOT NULL AND f.jank_type != '') AS jank_classified_frames,
 SUM(INSTR(f.jank_type,'App Deadline Missed')>0) AS app_deadline_jank_frames,
 SUM(INSTR(f.jank_type,'SurfaceFlinger CPU Deadline Missed')>0) AS sf_cpu_deadline_jank_frames,
 SUM(INSTR(f.jank_type,'SurfaceFlinger GPU Deadline Missed')>0) AS sf_gpu_deadline_jank_frames,
 SUM(INSTR(f.jank_type,'Buffer Stuffing')>0) AS buffer_stuffing_frames,
 SUM(INSTR(f.jank_type,'Prediction Error')>0) AS prediction_error_frames,
 SUM(f.present_type='Late Present') AS late_present_frames,
 SUM(CASE WHEN f.present_type = 'Dropped Frame' THEN 1 ELSE 0 END) AS dropped_frames,
 SUM(f.presented IS NOT NULL) AS display_linked_frames,
 COALESCE(i.interval_count,0) AS interval_count,
 i.present_interval_avg_ms, i.present_interval_min_ms, i.present_interval_max_ms
FROM frames f LEFT JOIN interval_stats i USING(class) GROUP BY f.class ORDER BY f.class;
