-- A refunded crypto order: its time is taken off the plan once.
alter table crypto_orders add column refunded_at timestamptz
    constraint crypto_orders_refund_after_payment check (refunded_at is null or paid_at is not null);

grant update (refunded_at) on crypto_orders to looptake_app;
