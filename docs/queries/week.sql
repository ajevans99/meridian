-- DuckDB. Run in a published run directory. One directory represents one week.
CREATE OR REPLACE VIEW facts AS
SELECT * FROM read_parquet('facts/date=*/family=*/*.parquet', hive_partitioning = true);

-- Follow the two parties competing at Detroit. Decisions are once per party,
-- boarding and loyalty rows once per traveler and flown segment.
SELECT opportunity, seq, traveler, kind, flight, cents, points, detail
FROM facts WHERE opportunity IN (1, 3) ORDER BY opportunity, seq;

-- Check the commercial and operations totals in manifest.json. USD cents.
SELECT
  coalesce(sum(try_cast(detail AS BIGINT)) FILTER (WHERE kind = 'supply'), 0) AS supply,
  count(*) FILTER (WHERE kind = 'boarding') AS boardings,
  coalesce(sum(cents) FILTER (WHERE kind = 'purchase'), 0) AS fares,
  coalesce(sum(cents) FILTER (WHERE kind = 'refund'), 0) AS refunds,
  coalesce(sum(cents) FILTER (WHERE kind = 'hotel'), 0) AS hotel,
  coalesce(sum(cents) FILTER (WHERE kind = 'service'), 0) AS service,
  sum(points) AS loyalty
FROM facts;

-- Every party with a cancelled flight needs a disposition. Expected zero rows.
SELECT DISTINCT c.opportunity
FROM facts c
WHERE c.kind='cancelled' AND NOT EXISTS (
    SELECT 1 FROM facts o WHERE o.opportunity=c.opportunity
    AND o.kind='outcome' AND o.detail IN ('Rebooked', 'Refunded', 'Unresolved')
);
