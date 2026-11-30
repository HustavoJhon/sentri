-- Where candidates may work from, as published ("LATAM", "USA",
-- "Worldwide"), joined with the unit separator (char 31). NULL = not stated.
ALTER TABLE opportunities ADD COLUMN work_from TEXT;

-- Published pay. Amounts are never converted; currency is ISO 4217 and the
-- period one of hour, day, week, month, year. NULL = not stated.
ALTER TABLE opportunities ADD COLUMN salary_min      INTEGER;
ALTER TABLE opportunities ADD COLUMN salary_max      INTEGER;
ALTER TABLE opportunities ADD COLUMN salary_currency TEXT;
ALTER TABLE opportunities ADD COLUMN salary_period   TEXT;
