-- Two mails about how a member uses the product: the month's credits run out, and a new account that
-- made nothing. Each has its own switch, and `nudged_at` keeps them at least three days apart.
alter table notification_preferences
    add column usage_high boolean not null default true,
    add column first_video boolean not null default true,
    add column nudged_at timestamptz;
