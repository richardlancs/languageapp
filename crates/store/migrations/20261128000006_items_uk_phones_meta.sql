-- Schema v1, part 6: UK transcriptions and structured item metadata from the content bank.

-- RP transcription (rule-derived until reviewed; see meta.uk_needs_review). Empty when unknown.
ALTER TABLE items ADD COLUMN phones_uk text NOT NULL DEFAULT '';

-- Content-bank metadata, written by clearspeak-seed:
--   target_phonemes  ARPAbet phones the item drills, e.g. ["TH", "S"]
--   contrast         minimal pairs only: {"a": "TH", "b": "S", "position": "onset"}, else absent
--   uk_needs_review  true while any UK transcription is rule-derived
--   words            [{"word": "think", "us": "TH IH1 NG K", "uk": "TH IH1 NG K"}] per-word phones,
--                    sent to scoring as expected pronunciations
ALTER TABLE items ADD COLUMN meta jsonb NOT NULL DEFAULT '{}'
    CHECK (jsonb_typeof(meta) = 'object');
