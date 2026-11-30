-- Phase 5A: strict scoring. Learner strictness, the three-level phone verdict
-- and the utterance check, all additive; NULL = stored before Phase 5A.

ALTER TABLE user_profiles
    ADD COLUMN scoring_strictness text NOT NULL DEFAULT 'clear'
        CHECK (scoring_strictness IN ('intelligible', 'clear', 'near_native'));

ALTER TABLE phone_results
    ADD COLUMN level text
        CHECK (level IN ('native', 'accented', 'wrong', 'unjudged')),
    ADD COLUMN p_accented real CHECK (p_accented BETWEEN 0 AND 1),
    ADD COLUMN p_wrong real CHECK (p_wrong BETWEEN 0 AND 1);

ALTER TABLE attempt_results
    ADD COLUMN utterance_status text
        CHECK (utterance_status IN ('matched', 'partial', 'off_target', 'no_speech'));

-- Native-item counts for the mastery gate (per user and skill, confident native rows).
CREATE INDEX phone_results_native_idx ON phone_results (user_id, skill_id) WHERE level = 'native';
