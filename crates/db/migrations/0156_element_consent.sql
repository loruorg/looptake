-- A character element can be the likeness of a real person, like an influencer. Its consent history
-- goes in the same append-only table, `influencer_consents` (0030): one row names an influencer or an
-- element, never both. The table keeps its name; its rows are about likenesses.

alter table influencer_consents alter column influencer_id drop not null;

alter table influencer_consents add column element_id uuid
    references elements (id) on delete cascade;

alter table influencer_consents add constraint influencer_consents_one_likeness
    check (num_nonnulls(influencer_id, element_id) = 1);

-- History of one element's likeness, newest first.
create index influencer_consents_element_idx on influencer_consents (element_id, created_at desc, id desc)
    where element_id is not null;

select looptake_assert_rls_complete();
