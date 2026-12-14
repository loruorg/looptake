-- Plans renamed to free, creator, pro, agency, plus what Stripe billing needs.
--
-- New teams start on `free`: trial credits once and no monthly grant.

alter table teams drop constraint teams_plan_valid;
update teams
   set plan = case plan
                  when 'starter' then 'creator'
                  when 'growth' then 'creator'
                  when 'ultra' then 'agency'
                  else plan
              end;
alter table teams alter column plan set default 'free';
alter table teams add constraint teams_plan_valid check (plan in ('free', 'creator', 'pro', 'agency'));

-- The Stripe customer, set when the first checkout completes.
alter table teams add column billing_customer_id text;

alter table subscriptions drop constraint subscriptions_plan_valid;
update subscriptions
   set plan = case plan
                  when 'starter' then 'creator'
                  when 'growth' then 'creator'
                  when 'ultra' then 'agency'
                  else plan
              end;
alter table subscriptions add constraint subscriptions_plan_valid
    check (plan in ('creator', 'pro', 'agency'));

-- Seats bought on top of the plan's included seats.
alter table subscriptions add column extra_seats integer not null default 0
    constraint subscriptions_extra_seats_non_negative check (extra_seats >= 0);

-- Webhook events already handled, so a redelivery does nothing.
create table billing_events (
    id text primary key,
    team_id uuid not null references teams (id) on delete cascade,
    event_type text not null,
    received_at timestamptz not null default now()
);

create index billing_events_team_idx on billing_events (team_id, received_at desc);

select looptake_enable_tenant_rls('billing_events');
grant select, insert on billing_events to looptake_app;
