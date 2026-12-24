, options AS (
    SELECT option_name AS name, option_value AS value
    FROM obj CROSS JOIN LATERAL pg_options_to_table(reloptions)
), defaults AS (
    SELECT name, reset_val AS value, 'pg_settings' AS source
    FROM pg_settings WHERE name IN (
        'autovacuum_vacuum_scale_factor','autovacuum_analyze_scale_factor',
        'autovacuum_vacuum_threshold','autovacuum_analyze_threshold',
        'autovacuum_vacuum_insert_threshold','autovacuum_vacuum_insert_scale_factor',
        'autovacuum_freeze_max_age','autovacuum_multixact_freeze_max_age',
        'autovacuum_vacuum_cost_delay','autovacuum_vacuum_cost_limit'
    )
    UNION ALL SELECT 'fillfactor','100','heap 固定默认值' FROM obj WHERE amname='heap'
)
SELECT name AS "参数名称", options.value AS "表级配置", defaults.value AS "默认值",
       defaults.source AS "默认值来源"
FROM options FULL JOIN defaults USING(name)
WHERE EXISTS (SELECT FROM obj WHERE relkind IN ('r','p'))
ORDER BY options.value IS NULL, name <> 'fillfactor', name
