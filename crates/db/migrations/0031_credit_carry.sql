-- Credit rollover: a second balance, its expiry date, and the two ledger types that move it.
--
-- Two columns on `teams`, not a lot table: the rule allows at most one live carry lot at a time,
-- so one balance and one date are exact. `looptake_core::plan::CarryRule::cap_credits` bounds the
-- one ambiguity (a leftover allowance versus the tail of a top-up). No new table, so no new policy.

-- The part of `credits_balance` that expires. `credits_balance` stays the whole balance; the grant
-- bucket is `credits_balance - carry_balance`, so the total is never derived.
alter table teams add column carry_balance bigint not null default 0;

-- When the carried balance dies. Null when there is nothing carried.
alter table teams add column carry_expires_at timestamptz;

alter table teams add constraint teams_carry_non_negative check (carry_balance >= 0);

-- Carry is a slice of the balance, so it can never exceed it (no double spend).
alter table teams add constraint teams_carry_within_balance
    check (carry_balance <= credits_balance);

-- A date needs credits under it, and carried credits need a date.
alter table teams add constraint teams_carry_dates_its_balance
    check ((carry_balance = 0) = (carry_expires_at is null));


-- How much of this row's `credits` moved the carry bucket, and under which date. Signed like
-- `credits`. The date lets a refund put carry back where it came from.
alter table credit_ledger add column carry_delta bigint not null default 0;
alter table credit_ledger add column carry_expires_at timestamptz;

-- A row that moved carry must give its expiry; a row that moved none must not.
alter table credit_ledger add constraint credit_ledger_carry_dates_its_movement
    check ((carry_delta = 0) = (carry_expires_at is null));

-- The two new types, and the entry_type list they join. Re-created rather than editing 0017, which
-- sqlx checksums. `looptake_db::schema_tests` compares this list with `LedgerEntryType::ALL`.
alter table credit_ledger drop constraint credit_ledger_type_valid;
alter table credit_ledger add constraint credit_ledger_type_valid
    check (entry_type in ('recurring', 'topup', 'spending', 'trial', 'spin', 'reward', 'refund', 'carryover', 'carry_expired'));

-- `carry_expired` is a second negative type, so 0017's sign rule is replaced by one complete rule.
alter table credit_ledger drop constraint credit_ledger_sign_matches_type;
alter table credit_ledger add constraint credit_ledger_sign_matches_type check (
    (entry_type in ('spending', 'carry_expired') and credits <= 0)
    or (entry_type not in ('spending', 'carry_expired') and credits >= 0)
);

-- What each type may do to the two buckets:
--
--   carryover      moves credits between buckets only: `credits` is zero, carry is positive.
--   carry_expired  removes the carry from the balance: the two amounts are equal.
--   everything else moves at most as much carry as credits, in the same direction. A
--                  spend of 50 that drew 20 from carry is (-50, -20); its refund is (+50, +20).
alter table credit_ledger add constraint credit_ledger_carry_matches_type check (
    case entry_type
        when 'carryover' then credits = 0 and carry_delta > 0
        when 'carry_expired' then carry_delta = credits
        else carry_delta = 0
             or (credits < 0 and carry_delta < 0 and carry_delta >= credits)
             or (credits > 0 and carry_delta > 0 and carry_delta <= credits)
    end
);


-- Carried balance still spendable at `p_at`. `p_at` comes from `looptake_core::Clock` so tests can
-- hit the boundary. Expiry is exclusive, matching `Wallet::carry_is_live_at`.
create or replace function looptake_live_carry(
    p_carry bigint,
    p_expires_at timestamptz,
    p_at timestamptz
) returns bigint
    language sql
    immutable
as $$
    select case
        when p_expires_at is null or p_expires_at <= p_at then 0
        else greatest(p_carry, 0)
    end
$$;

-- How much of a spend of `p_cost` comes out of carry. The grant goes first, so carry keeps its
-- stamped date and refunds touching carry stay rare. A negative grant balance is not money:
-- `greatest(..., 0)` keeps it from being spent.
create or replace function looptake_carry_draw(
    p_grant bigint,
    p_carry bigint,
    p_expires_at timestamptz,
    p_cost bigint,
    p_at timestamptz
) returns bigint
    language sql
    immutable
as $$
    select least(
        greatest(p_cost - greatest(p_grant, 0), 0),
        looptake_live_carry(p_carry, p_expires_at, p_at)
    )
$$;

comment on function looptake_carry_draw(bigint, bigint, timestamptz, bigint, timestamptz) is
    'How much of a spend must come out of the carry bucket. The grant is drawn down first.';
