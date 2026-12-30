/**
 * Plan and billing (`GET /api/session/billing`): the plan, the month's usage bar, what is left in
 * reference jobs, the plans to choose, the Customer Portal, the invoices
 * and, with billing off, the month's provider cost and the spend caps.
 *
 * A card plan changes only through Stripe: Checkout for a first plan, the Portal after that (card,
 * plan, seats, cancel). A crypto payment buys 1 or 12 months, which more payments extend or change.
 * The webhooks update the team; this screen reads it back.
 */
import { useEffect, useState } from 'react';
import type { CSSProperties } from 'react';
import { SESSION_API, apiErrorMessage, apiRequest, field } from '../../lib/api';
import { dollars, formatUsd } from '../../lib/catalog';
import { credits, isUsedUp, parseUsage, resetDay, usedShare } from '../../lib/usage';
import type { Usage } from '../../lib/usage';
import { count } from '../../lib/analytics';
import { receiptLink } from '../../lib/teamBilling';
import SpendCaps from './SpendCaps';
import Mascot from './Mascot';
import { Empty, Failed, Loading } from './ScreenState';
import { EMPTY_MEDIA } from '../../data/toolMedia';
import { useLoad } from './useLoad';
import { num, rows, str } from './parse';
import { dateLabel, int } from './format';

interface Estimate {
  readonly label: string;
  readonly moreLikeThis: number | null;
}

interface PlanChoice {
  readonly id: string;
  readonly name: string;
  readonly sold: boolean;
  readonly perSeat: boolean;
  readonly monthlyCents: number | null;
  readonly yearlyCents: number | null;
  readonly minSeats: number;
  readonly maxSeats: number | null;
  readonly popular: boolean;
  readonly contactSales: boolean;
}

interface Overview {
  readonly usage: Usage;
  readonly configured: boolean;
  readonly crypto: boolean;
  readonly hasCustomer: boolean;
  readonly seatsUsed: number;
  readonly estimates: readonly Estimate[];
  readonly plans: readonly PlanChoice[];
}

interface Bill {
  readonly id: string;
  readonly label: string;
  readonly status: string;
  readonly cents: number;
  readonly createdAt: string | null;
  readonly url: string | null;
}

const centsOrNull = (value: unknown): number | null => (typeof value === 'number' && Number.isFinite(value) ? value : null);

function toOverview(data: unknown): Overview | null {
  const usage = parseUsage(data);
  if (usage === null) return null;
  return {
    usage,
    configured: field(data, 'configured') === true,
    crypto: field(data, 'crypto') === true,
    hasCustomer: field(data, 'hasCustomer') === true,
    seatsUsed: num(data, 'seatsUsed'),
    estimates: rows(data, 'estimates').map((row) => ({
      label: str(row, 'label') ?? '',
      moreLikeThis: centsOrNull(field(row, 'moreLikeThis')),
    })),
    plans: rows(data, 'plans').map((row) => ({
      id: str(row, 'id') ?? '',
      name: str(row, 'name') ?? '',
      sold: field(row, 'sold') === true,
      perSeat: field(row, 'perSeat') === true,
      monthlyCents: centsOrNull(field(row, 'monthlyCents')),
      yearlyCents: centsOrNull(field(row, 'yearlyCents')),
      minSeats: num(row, 'minSeats', 1),
      maxSeats: centsOrNull(field(row, 'maxSeats')),
      popular: field(row, 'popular') === true,
      contactSales: field(row, 'contactSales') === true,
    })),
  };
}

function toBills(data: unknown): readonly Bill[] {
  const invoices = rows(data, 'invoices').map((row) => ({
    id: str(row, 'id') ?? '',
    label: str(row, 'number') ?? 'Invoice',
    status: str(row, 'status') ?? '',
    cents: num(row, 'amountPaidCents') || num(row, 'amountDueCents'),
    createdAt: str(row, 'createdAt'),
    url: receiptLink(field(row, 'hostedUrl')) ?? receiptLink(field(row, 'pdfUrl')),
  }));
  // Crypto payments, and the top-ups from before plans.
  const receipts = rows(data, 'receipts').map((row) => ({
    id: str(row, 'id') ?? '',
    label: str(row, 'method') === 'crypto' ? 'Crypto payment' : 'Top-up receipt',
    status: 'paid',
    cents: num(row, 'amountCents'),
    createdAt: str(row, 'createdAt'),
    url: receiptLink(field(row, 'receiptUrl')),
  }));
  return [...invoices, ...receipts];
}

function checkoutOutcome(): string | null {
  if (typeof window === 'undefined') return null;
  return new URLSearchParams(window.location.search).get('checkout');
}

const STATUS: Record<string, string> = {
  free: 'Free',
  active: 'Active',
  canceling: 'Ends at the period end',
  past_due: 'Payment failed',
  canceled: 'Canceled',
};

const CHECKOUT = `${SESSION_API}/billing/checkout`;
const PORTAL = `${SESSION_API}/billing/portal`;

/** Goes to a payment page the API made: Stripe's Checkout or Customer Portal, or a crypto invoice. */
async function goTo(path: typeof CHECKOUT | typeof PORTAL, body: unknown): Promise<void> {
  const data = await apiRequest<unknown>('POST', path, { body });
  const url = field(data, 'url');
  if (typeof url === 'string' && url.startsWith('https://')) window.location.assign(url);
}

function PlanCard({ data, onError }: { readonly data: Overview; readonly onError: (message: string) => void }) {
  const { usage } = data;
  const plan = usage.plan;
  const [busy, setBusy] = useState(false);
  const share = usedShare(usage.balance);
  const balance = usage.balance;
  async function portal() {
    setBusy(true);
    try {
      await goTo(PORTAL, {});
    } catch (cause) {
      onError(apiErrorMessage(cause));
    } finally {
      setBusy(false);
    }
  }
  return (
    <div className="lt-panel lt-billing-hero">
      <div className="lt-billing-balance">
        <p className="lt-stat-label">
          {plan?.prepaidUntil ? `Paid until ${dateLabel(plan.prepaidUntil)}` : (STATUS[plan?.status ?? 'free'] ?? 'Plan')}
        </p>
        <p className="lt-billing-figure">
          <span className="lt-stat-value">{plan?.name ?? 'Free'}</span>
          {plan?.interval && <span className="lt-billing-usd">{plan.interval === 'yearly' ? 'Yearly' : 'Monthly'}</span>}
        </p>
        {plan !== null && plan.seats > 1 && (
          <p className="lt-dim">
            <span className="lt-num">{int(data.seatsUsed)}</span> of <span className="lt-num">{int(plan.seats)}</span> seats used
          </p>
        )}
      </div>
      <div className="lt-billing-side">
        <div className="lt-meter">
          <div className="lt-billing-meter-head">
            <p className="lt-stat-label">Credits this month</p>
            <p className="lt-num">
              {balance ? `${credits(balance.used)} of ${credits(balance.total)} used` : 'Unknown'}, resets {resetDay(usage)}
            </p>
          </div>
          <div className="lt-meter-track lt-billing-meter" aria-hidden="true">
            <div className="lt-meter-fill" style={{ '--lt-meter-value': share } as CSSProperties} />
          </div>
        </div>
        {plan?.status === 'past_due' && (
          <p className="lt-callout lt-callout-warn">
            The last payment failed. Update the card by {dateLabel(plan.graceEndsAt)}, or the team moves to Free.
          </p>
        )}
        {isUsedUp(usage) && (
          <p className="lt-callout lt-callout-warn">
            This month&rsquo;s credits are used up. Use your own provider keys, upgrade, or wait for {resetDay(usage)}.
          </p>
        )}
        {data.configured && data.hasCustomer && plan?.managedByStripe && (
          <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" aria-busy={busy} onClick={() => void portal()}>
            Change plan, seats or card
          </button>
        )}
      </div>
    </div>
  );
}

type Method = 'card' | 'crypto';

function PlanRow({
  plan,
  method,
  yearly,
  current,
  prepaid,
  busy,
  onChoose,
}: {
  readonly plan: PlanChoice;
  readonly method: Method;
  readonly yearly: boolean;
  readonly current: Usage['plan'];
  readonly prepaid: boolean;
  readonly busy: string | null;
  readonly onChoose: (plan: PlanChoice, seats: number) => void;
}) {
  const own = prepaid && current?.id === plan.id;
  const [typed, setTyped] = useState(String(own ? current.seats : plan.minSeats));
  const seats = Number(typed);
  const allowed = Number.isInteger(seats) && seats >= plan.minSeats && (plan.maxSeats === null || seats <= plan.maxSeats);
  const cents = yearly ? plan.yearlyCents : plan.monthlyCents;
  const total = cents === null ? null : (cents / 100) * seats * (yearly ? 12 : 1);
  const seatsId = `lt-seats-${plan.id}`;
  return (
    <div className="lt-plan-row">
      <p className="lt-stat-label lt-plan-row-name">
        {plan.name}
        {plan.popular && <span className="lt-badge">Most popular</span>}
      </p>
      <p className="lt-num lt-plan-row-price">
        {cents === null ? '' : `${dollars(cents / 100)} a month${plan.perSeat ? ' a seat' : ''}`}
        {method === 'crypto' && total !== null && allowed && `, ${dollars(total)} for ${yearly ? '12 months' : '1 month'}`}
      </p>
      {plan.perSeat && (
        <p className="lt-cluster lt-plan-row-seats">
          <label htmlFor={seatsId}>Seats</label>
          <input
            id={seatsId}
            className="lt-input lt-billing-seats"
            type="number"
            inputMode="numeric"
            min={plan.minSeats}
            max={plan.maxSeats ?? undefined}
            value={typed}
            aria-invalid={!allowed}
            onChange={(event) => setTyped(event.target.value)}
          />
          <span className="lt-dim">
            {plan.minSeats} to {plan.maxSeats}
          </span>
        </p>
      )}
      <button
        type="button"
        className={plan.popular ? 'lt-btn lt-btn-primary lt-btn-sm' : 'lt-btn lt-btn-quiet lt-btn-sm'}
        aria-busy={busy === plan.id}
        disabled={busy !== null || !allowed}
        onClick={() => onChoose(plan, seats)}
      >
        {own && seats === current.seats ? 'Add time' : `Choose ${plan.name}`}
      </button>
    </div>
  );
}

function Choices({ data, onError }: { readonly data: Overview; readonly onError: (message: string) => void }) {
  const prepaid = data.usage.plan?.prepaidUntil != null;
  const [yearly, setYearly] = useState(true);
  const [method, setMethod] = useState<Method>(prepaid ? 'crypto' : 'card');
  const [busy, setBusy] = useState<string | null>(null);
  async function choose(plan: PlanChoice, seats: number) {
    setBusy(plan.id);
    try {
      count('checkout', { plan: plan.id, method });
      await goTo(CHECKOUT, { plan: plan.id, interval: yearly ? 'yearly' : 'monthly', seats, method });
    } catch (cause) {
      onError(apiErrorMessage(cause));
    } finally {
      setBusy(null);
    }
  }
  const sold = data.plans.filter((plan) => plan.sold);
  return (
    <section aria-labelledby="lt-plans">
      <div className="lt-section-head">
        <h2 id="lt-plans">{prepaid ? 'Add time or change the plan' : 'Choose a plan'}</h2>
        <div className="lt-cluster">
          {data.crypto && !prepaid && (
            <div className="lt-seg" role="radiogroup" aria-label="Pay with">
              <span className="lt-seg-pill" data-at={method === 'card' ? 0 : 1} aria-hidden="true" />
              {(['card', 'crypto'] as const).map((value) => (
                <button
                  key={value}
                  type="button"
                  role="radio"
                  aria-checked={method === value}
                  onClick={() => setMethod(value)}
                >
                  {value === 'card' ? 'Card' : 'Crypto'}
                </button>
              ))}
            </div>
          )}
          <label className="lt-cluster">
            <input type="checkbox" checked={yearly} onChange={(event) => setYearly(event.target.checked)} />
            <span>{method === 'crypto' ? '12 months' : 'Billed yearly'}</span>
          </label>
        </div>
      </div>
      <div className="lt-panel lt-billing-meters">
        {sold.map((plan) => (
          <PlanRow
            key={plan.id}
            plan={plan}
            method={method}
            yearly={yearly}
            current={data.usage.plan}
            prepaid={prepaid}
            busy={busy}
            onChoose={(chosen, seats) => void choose(chosen, seats)}
          />
        ))}
        <p className="lt-dim">
          {method === 'card'
            ? 'Seats and upgrades change in the billing portal after you subscribe. An upgrade applies now. A downgrade applies at the period end. '
            : prepaid
              ? 'More time of your plan is added at its end. Another plan starts now, and the time left on this one moves to it at the prices of the two plans. '
              : 'One payment, which does not renew. We send a reminder 7 days and 1 day before the plan ends. '}
          <a href="/pricing">Compare plans</a>.
        </p>
      </div>
    </section>
  );
}

export default function Billing() {
  // Read after mount: the server render has no query string.
  const [outcome, setOutcome] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    const back = checkoutOutcome();
    setOutcome(back);
    if (back === 'success' || back === 'crypto') count('plan_paid', { method: back === 'crypto' ? 'crypto' : 'card' });
  }, []);

  const billing = useLoad<Overview | null>(
    (signal) => apiRequest<unknown>('GET', `${SESSION_API}/billing`, { signal }).then(toOverview),
    [],
  );
  const bills = useLoad<readonly Bill[]>(
    (signal) => apiRequest<unknown>('GET', `${SESSION_API}/billing/invoices`, { signal }).then(toBills),
    [],
  );

  const data = billing.data;
  const off = data?.usage.billing === 'off';
  const plan = data?.usage.plan;
  const canBuy = data?.configured && ((plan?.status ?? 'free') === 'free' || plan?.prepaidUntil != null);

  return (
    <div className="lt-screen lt-billing-screen">
      {outcome === 'success' && (
        <div className="lt-panel lt-billing-done" role="status">
          <Mascot mood="happy" size={56} />
          <p>Payment received. The plan starts in a few seconds.</p>
          <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" onClick={billing.reload}>
            Refresh
          </button>
        </div>
      )}
      {outcome === 'crypto' && (
        <div className="lt-panel lt-billing-done" role="status">
          <Mascot mood="happy" size={56} />
          <p>The plan starts when the network confirms the payment. We send you a mail then.</p>
          <button type="button" className="lt-btn lt-btn-quiet lt-btn-sm" onClick={billing.reload}>
            Refresh
          </button>
        </div>
      )}
      {outcome === 'cancelled' && (
        <div className="lt-panel lt-billing-done" role="status">
          <p>Checkout was cancelled. Nothing was charged.</p>
        </div>
      )}
      {error !== null && (
        <p className="lt-callout lt-callout-warn" role="alert">
          {error}
        </p>
      )}

      <section aria-labelledby="lt-plan">
        <div className="lt-section-head">
          <h2 id="lt-plan">{off ? 'Usage' : 'Plan'}</h2>
          {!off && (
            <a className="lt-btn lt-btn-quiet lt-btn-sm" href="/pricing">
              Plans
            </a>
          )}
        </div>

        {billing.error != null && !data ? (
          <Failed error={billing.error} onRetry={billing.reload} title="The plan could not load." />
        ) : !data ? (
          <Loading label="Loading the plan" rows={1} height="8.5rem" />
        ) : off ? (
          <div className="lt-panel lt-billing-hero">
            <div className="lt-billing-balance">
              <p className="lt-stat-label">Provider cost this month</p>
              <p className="lt-billing-figure">
                <span className="lt-stat-value">{formatUsd(data.usage.costUsd ?? 0)}</span>
              </p>
            </div>
            <p className="lt-dim lt-billing-claims">
              Billing is off on this server: no plan and no limit. Every job is recorded at the provider's price. Set spend caps
              below to stop paid jobs past an amount.
            </p>
          </div>
        ) : (
          <PlanCard data={data} onError={setError} />
        )}
      </section>

      {data && !off && (
        <div className="lt-billing-pair">
          <section aria-labelledby="lt-left">
            <div className="lt-section-head">
              <h2 id="lt-left">Left this month</h2>
            </div>
            <div className="lt-panel lt-billing-meters">
              {data.estimates.map((estimate) => (
                <div key={estimate.label} className="lt-billing-meter-head">
                  <p className="lt-stat-label">{estimate.label}</p>
                  <p className="lt-num">{estimate.moreLikeThis === null ? '-' : `about ${int(estimate.moreLikeThis)} more`}</p>
                </div>
              ))}
            </div>
          </section>

        </div>
      )}

      {data && !off && canBuy && <Choices data={data} onError={setError} />}

      {off && <SpendCaps />}

      {!off && (
        <section aria-labelledby="lt-invoices">
          <div className="lt-section-head">
            <h2 id="lt-invoices">Invoices</h2>
          </div>
          {bills.error != null && bills.data === null ? (
            <Failed error={bills.error} onRetry={bills.reload} title="The invoices could not load." />
          ) : bills.data === null ? (
            <Loading label="Loading the invoices" rows={3} height="2.75rem" />
          ) : bills.data.length === 0 ? (
            <Empty title="No invoices yet" media={EMPTY_MEDIA.runs}>
              Each payment shows here with a link to its invoice.
            </Empty>
          ) : (
            <div className="lt-table-wrap" tabIndex={0} role="region" aria-label="Invoices">
              <table className="lt-table">
                <thead>
                  <tr>
                    <th scope="col">Date</th>
                    <th scope="col">Invoice</th>
                    <th scope="col" className="lt-num">
                      Amount
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {bills.data.map((bill, index) => (
                    <tr key={bill.id || index}>
                      <td>{dateLabel(bill.createdAt)}</td>
                      <td>
                        {bill.url ? (
                          <a href={bill.url} target="_blank" rel="noopener noreferrer">
                            {bill.label}
                          </a>
                        ) : (
                          bill.label
                        )}
                        {bill.status !== 'paid' && <span className="lt-cell-sub">{bill.status}</span>}
                      </td>
                      <td className="lt-num">{dollars(bill.cents / 100)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </section>
      )}
    </div>
  );
}
