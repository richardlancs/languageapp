-- Schema v1, part 1: shared helpers and domain types.
-- Requires PostgreSQL 16+. gen_random_uuid() is built in (no pgcrypto needed).

-- Keeps updated_at current on every UPDATE.
CREATE FUNCTION set_updated_at() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    NEW.updated_at := now();
    RETURN NEW;
END;
$$;

-- The 39 CMU ARPAbet phones, without stress digits. Must match
-- content/phonemes.json and clearspeak_domain::Phoneme.
CREATE DOMAIN arpabet_phone AS text CHECK (VALUE IN (
    'AA', 'AE', 'AH', 'AO', 'AW', 'AY', 'B', 'CH', 'D', 'DH', 'EH', 'ER', 'EY',
    'F', 'G', 'HH', 'IH', 'IY', 'JH', 'K', 'L', 'M', 'N', 'NG', 'OW', 'OY', 'P',
    'R', 'S', 'SH', 'T', 'TH', 'UH', 'UW', 'V', 'W', 'Y', 'Z', 'ZH'
));

-- Skill ID syntax (docs/02-system-architecture.md, "Skill IDs"). Phone symbols
-- are syntax-checked here; membership in content/skills.yaml is checked by the
-- content loader.
CREATE DOMAIN skill_id AS text CHECK (VALUE ~ (
    '^(phone:[A-Z]{1,2}(@[a-z0-9_]+)?'
    || '|contrast:[A-Z]{1,2}-[A-Z]{1,2}'
    || '|stress:[a-z0-9_]+'
    || '|rhythm:[a-z0-9_]+)$'
));

-- CEFR level.
CREATE DOMAIN cefr_level AS text CHECK (VALUE IN ('A1', 'A2', 'B1', 'B2', 'C1', 'C2'));

-- L1 / language code: ISO 639-1 or 639-3, lowercase (zh, yue, ja, ko, vi, hi, ...).
CREATE DOMAIN l1_code AS text CHECK (VALUE ~ '^[a-z]{2,3}$');

-- Target accent.
CREATE DOMAIN accent AS text CHECK (VALUE IN ('us', 'uk'));
