-- B-roll cutaways in a composed video are charged in credits, per cutaway.
alter table credit_ledger drop constraint credit_ledger_spending_type_valid;
alter table credit_ledger add constraint credit_ledger_spending_type_valid
    check (spending_type is null or spending_type in ('image', 'premium_video', 'influencer_video_per_second', 'influencer_preview', 'studio_render', 'tts_per_15s', 'clip_minute', 'music', 'lab', 'language_model', 'broll'));
