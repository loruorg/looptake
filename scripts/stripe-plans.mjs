#!/usr/bin/env node
/**
 * Creates or updates the Stripe products, prices and Customer Portal configuration the plans in
 * `crates/core/src/plan.rs` need. Idempotent: a price is found by its lookup key
 * (`looptake_<plan>_<interval>`), a product by `metadata[plan]`, the portal configuration by
 * `metadata[product]`. A changed amount makes a new price and moves the lookup key to it; Stripe
 * prices cannot change.
 *
 *     acct stripe node scripts/stripe-plans.mjs --dry-run   # print what it would do, write nothing
 *     acct stripe node scripts/stripe-plans.mjs             # test-mode key only
 *     acct stripe node scripts/stripe-plans.mjs --live      # a live key, after review
 *
 * Reads the key from `STRIPE_LOOPTAKE_API_KEY` and never prints it. Without a key, `--dry-run`
 * prints the plan from the code alone. Reads the figures from `apps/web/src/data/plans.gen.ts`,
 * which `scripts/check-plans.mjs` keeps equal to the Rust table (Node 22.18+ strips its types).
 */
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const DRY_RUN = process.argv.includes('--dry-run');
const LIVE = process.argv.includes('--live');
const KEY = process.env.STRIPE_LOOPTAKE_API_KEY ?? '';
const API = 'https://api.stripe.com/v1';

/** The tag every Looptake object carries, as `crates/providers/src/stripe.rs` checks it. */
const PRODUCT_TAG = 'looptake';
/** What a customer's card statement shows. Without it, it shows the company's name. */
const STATEMENT = 'LOOPTAKE.COM';
const LOOKUP_KEY_PREFIX = 'looptake_';

const { GENERATED_PLANS } = await import(pathToFileURL(join(ROOT, 'apps/web/src/data/plans.gen.ts')).href);

/** Every price to sell: a sold plan in each interval, with Stripe's amount and recurrence. */
function wanted() {
  const out = [];
  for (const plan of GENERATED_PLANS) {
    if (plan.contactSales || plan.monthlyCents === null || plan.yearlyCents === null) continue;
    out.push(
      { plan, interval: 'monthly', every: 'month', amount: plan.monthlyCents },
      { plan, interval: 'yearly', every: 'year', amount: plan.yearlyCents * 12 },
    );
  }
  return out.map((price) => ({ ...price, lookupKey: `${LOOKUP_KEY_PREFIX}${price.plan.id}_${price.interval}` }));
}

/** A form body, as Stripe takes it. */
function form(fields) {
  const body = new URLSearchParams();
  for (const [name, value] of fields) body.append(name, String(value));
  return body;
}

async function stripe(method, path, fields = []) {
  const url = method === 'GET' && fields.length ? `${API}${path}?${form(fields)}` : `${API}${path}`;
  const response = await fetch(url, {
    method,
    headers: {
      Authorization: `Bearer ${KEY}`,
      ...(method === 'POST' ? { 'Content-Type': 'application/x-www-form-urlencoded' } : {}),
    },
    body: method === 'POST' ? form(fields) : undefined,
  });
  const json = await response.json();
  if (!response.ok) throw new Error(`${method} ${path}: ${json?.error?.message ?? response.status}`);
  return json;
}

/** Writes, or says what it would write. */
async function write(what, path, fields) {
  if (DRY_RUN) {
    console.log(`  would ${what}`);
    return { id: `dry_${path.replace(/\W/g, '_')}` };
  }
  const result = await stripe('POST', path, fields);
  console.log(`  ${what}: ${result.id}`);
  return result;
}

async function product(plan, existing) {
  const found = existing.find((p) => p.metadata?.product === PRODUCT_TAG && p.metadata?.plan === plan.id);
  const name = `Looptake ${plan.name}`;
  if (found && found.name === name && found.active && found.statement_descriptor === STATEMENT) return found;
  if (found) {
    return write(`update product ${found.id} (${name})`, `/products/${found.id}`, [
      ['name', name],
      ['active', 'true'],
      ['statement_descriptor', STATEMENT],
    ]);
  }
  return write(`create product ${name}`, '/products', [
    ['name', name],
    ['statement_descriptor', STATEMENT],
    ['metadata[product]', PRODUCT_TAG],
    ['metadata[plan]', plan.id],
  ]);
}

async function price(want, productId, current) {
  const same =
    current &&
    current.active &&
    current.unit_amount === want.amount &&
    current.currency === 'usd' &&
    current.recurring?.interval === want.every &&
    current.product === productId;
  if (same) {
    console.log(`  ${want.lookupKey}: unchanged (${current.id})`);
    return current;
  }
  return write(`create price ${want.lookupKey} at ${want.amount} cents a ${want.every}`, '/prices', [
    ['product', productId],
    ['currency', 'usd'],
    ['unit_amount', want.amount],
    ['recurring[interval]', want.every],
    ['lookup_key', want.lookupKey],
    // Moves the key off the old price, so Checkout sells the new amount at once.
    ['transfer_lookup_key', 'true'],
    ['metadata[product]', PRODUCT_TAG],
    ['metadata[plan]', want.plan.id],
    ['metadata[interval]', want.interval],
  ]);
}

/**
 * The Customer Portal: card, invoices, cancel at the period end, and plan or seat changes among
 * the plans' prices. An upgrade applies now with proration; a downgrade waits for the period end.
 */
async function portal(products) {
  const fields = [
    ['business_profile[headline]', 'Manage your Looptake plan'],
    ['features[invoice_history][enabled]', 'true'],
    ['features[payment_method_update][enabled]', 'true'],
    ['features[customer_update][enabled]', 'true'],
    ['features[customer_update][allowed_updates][]', 'email'],
    ['features[customer_update][allowed_updates][]', 'address'],
    ['features[customer_update][allowed_updates][]', 'tax_id'],
    ['features[subscription_cancel][enabled]', 'true'],
    ['features[subscription_cancel][mode]', 'at_period_end'],
    ['features[subscription_update][enabled]', 'true'],
    ['features[subscription_update][default_allowed_updates][]', 'price'],
    ['features[subscription_update][default_allowed_updates][]', 'quantity'],
    ['features[subscription_update][proration_behavior]', 'create_prorations'],
    ['features[subscription_update][schedule_at_period_end][conditions][0][type]', 'decreasing_item_amount'],
    ['features[subscription_update][schedule_at_period_end][conditions][1][type]', 'shortening_interval'],
    ['metadata[product]', PRODUCT_TAG],
  ];
  products.forEach(({ productId, priceIds }, i) => {
    fields.push([`features[subscription_update][products][${i}][product]`, productId]);
    for (const id of priceIds) fields.push([`features[subscription_update][products][${i}][prices][]`, id]);
  });
  if (DRY_RUN && !KEY) return write('create or update the portal configuration', '/billing_portal/configurations', fields);
  const configurations = await stripe('GET', '/billing_portal/configurations', [['limit', 100]]);
  const found = configurations.data.find((c) => c.metadata?.product === PRODUCT_TAG);
  return found
    ? write(`update portal configuration ${found.id}`, `/billing_portal/configurations/${found.id}`, fields)
    : write('create the portal configuration', '/billing_portal/configurations', fields);
}

async function main() {
  if (!KEY && !DRY_RUN) {
    console.error('stripe-plans: STRIPE_LOOPTAKE_API_KEY is not set. Run it with `acct stripe`, or add --dry-run.');
    process.exit(1);
  }
  const live = KEY.startsWith('sk_live_') || KEY.startsWith('rk_live_');
  if (live && !LIVE && !DRY_RUN) {
    console.error('stripe-plans: the key is a live-mode key. Pass --live to write live prices.');
    process.exit(1);
  }
  const prices = wanted();
  console.log(
    `stripe-plans: ${prices.length} prices${DRY_RUN ? ', dry run' : ''}${KEY ? (live ? ', live mode' : ', test mode') : ', no key'}`,
  );

  const existingProducts = KEY ? (await stripe('GET', '/products', [['limit', 100]])).data : [];
  const existingPrices = KEY
    ? (await stripe('GET', '/prices', [['limit', 100], ...prices.map((p) => ['lookup_keys[]', p.lookupKey])])).data
    : [];

  const byPlan = new Map();
  for (const want of prices) {
    if (!byPlan.has(want.plan.id)) {
      console.log(`${want.plan.name}`);
      const made = await product(want.plan, existingProducts);
      byPlan.set(want.plan.id, { productId: made.id, priceIds: [] });
    }
    const entry = byPlan.get(want.plan.id);
    const current = existingPrices.find((p) => p.lookup_key === want.lookupKey);
    const made = await price(want, entry.productId, current);
    entry.priceIds.push(made.id);
  }
  console.log('Customer Portal');
  await portal([...byPlan.values()]);
  console.log('stripe-plans: done');
}

await main();
