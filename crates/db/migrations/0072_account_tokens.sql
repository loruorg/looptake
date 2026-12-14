-- Password reset and email verification. One live token of each kind per person, stored as a
-- digest on the identity row, which is already reachable without a tenant.
alter table users add column password_reset_hash bytea;
alter table users add column password_reset_expires_at timestamptz;
alter table users add column email_verify_hash bytea;
alter table users add column email_verify_expires_at timestamptz;

create unique index users_password_reset_hash_key on users (password_reset_hash)
    where password_reset_hash is not null;
create unique index users_email_verify_hash_key on users (email_verify_hash)
    where email_verify_hash is not null;
