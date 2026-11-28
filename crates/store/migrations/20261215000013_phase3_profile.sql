-- Phase 3, part 13: UI locale, time zone and notification preferences on the profile.
-- ui_locale defaults from l1 (yue -> zh-Hant, zh -> zh-Hans, ja, ko, vi, hi), en otherwise.

ALTER TABLE user_profiles
    ADD COLUMN ui_locale text NOT NULL DEFAULT 'en'
        CHECK (ui_locale IN ('en', 'zh-Hans', 'zh-Hant', 'ja', 'ko', 'vi', 'hi')),
    -- IANA zone; NULL = UTC.
    ADD COLUMN time_zone text CHECK (length(time_zone) BETWEEN 1 AND 64),
    ADD COLUMN notify_weekly_report_email boolean NOT NULL DEFAULT false;

UPDATE user_profiles SET ui_locale = CASE l1::text
    WHEN 'zh' THEN 'zh-Hans' WHEN 'yue' THEN 'zh-Hant' WHEN 'ja' THEN 'ja'
    WHEN 'ko' THEN 'ko' WHEN 'vi' THEN 'vi' WHEN 'hi' THEN 'hi' ELSE 'en' END
WHERE l1 IS NOT NULL;
