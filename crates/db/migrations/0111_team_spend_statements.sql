-- Caps share the balance row lock with holds. Ledger attribution survives deleted work.
alter table teams add column monthly_spend_cap_credits bigint
    check (monthly_spend_cap_credits >= 0);
alter table teams add column billing_company text not null default '';
alter table teams add column billing_address text not null default '';
alter table teams add column billing_tax_id text not null default '';
alter table workspaces add column monthly_spend_cap_credits bigint
    check (monthly_spend_cap_credits >= 0);
alter table credit_ledger add column workspace_id uuid;
alter table topups add column method text not null default 'card';
alter table topups add column receipt_url text;

-- Restore attribution for existing runs before their source rows can be deleted.
alter table credit_ledger no force row level security;
alter table lab_items no force row level security;
alter table lab_runs no force row level security;
alter table content no force row level security;
alter table creations no force row level security;
alter table influencers no force row level security;
alter table influencer_videos no force row level security;
update credit_ledger l set workspace_id = r.workspace_id, model = coalesce(l.model, i.model)
  from lab_items i join lab_runs r on r.id = i.run_id
 where l.ref_id = i.id and l.ref_kind = 'lab_item' and l.team_id = r.team_id;
update credit_ledger l set workspace_id = c.workspace_id from content c
 where l.ref_id = c.id and l.ref_kind = 'content' and l.team_id = c.team_id;
update credit_ledger l set workspace_id = c.workspace_id from creations c
 where l.ref_id = c.id and l.ref_kind = 'creation' and l.team_id = c.team_id;
update credit_ledger l set workspace_id = i.workspace_id from influencers i
 where l.ref_id = i.id and l.ref_kind = 'influencer' and l.team_id = i.team_id;
update credit_ledger l set workspace_id = v.workspace_id from influencer_videos v
 where l.ref_id = v.id and l.ref_kind = 'influencer_video' and l.team_id = v.team_id;
alter table credit_ledger force row level security;
alter table lab_items force row level security;
alter table lab_runs force row level security;
alter table content force row level security;
alter table creations force row level security;
alter table influencers force row level security;
alter table influencer_videos force row level security;

create index credit_ledger_team_month_idx on credit_ledger (team_id, created_at, workspace_id);
