SELECT
 COALESCE(SUM(CASE WHEN severity='data_loss' AND value>0 THEN 1 ELSE 0 END),0) AS data_loss_stat_count,
 COALESCE(SUM(CASE WHEN severity='error' AND value>0 THEN 1 ELSE 0 END),0) AS error_stat_count
FROM stats;
