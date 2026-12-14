/**
 * Plan and billing (`GET /api/session/billing`): the plan, the month's usage bar, what is left in
 * reference jobs, the unlimited models, the plans to choose, the Customer Portal, the invoices
 * and, with billing off, the month's provider cost and the spend caps.
 *
 * The plan changes only through Stripe: Checkout for a first plan, the Portal after that (card,
 * plan, seats, cancel). The webhook updates the team; this screen reads it back.
 */
import { useEffect, useState } from 'react';
import type { CSSProperties } from 'react';
import { SESSION_API, apiErrorMessage, apiRequest, field } from '../../lib/api';
import { dollars, formatUsd } from '../../lib/catalog';
import { credits, isUsedUp, parseUsage, resetDay, usedShare } from '../../lib/usage';
import type { Usage } from '../../lib/usage';
import { receiptLink } from '../../lib/teamBilling';
import SpendCaps from './SpendCaps';
import Mascot from './Mascot';
import { Empty, Failed, Loading } from './ScreenState';
import { EMPTY_MEDIA } from '../../data/toolMedia';
import { useLoad } from './useLoad';
import { list, num, rows, str } from './parse';
import { dateLabel, int } from './format';

interface Estimate {
  readonly label: string;
  readonly moreLikeThis: number | null;
}

interface Offer {
  readonly model: string;
  readonly tier: string;
  readonly maxSeconds: number | null;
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
  readonly hasCustomer: boolean;
  readonly seatsUsed: number;
  readonly estimates: readonly Estimate[];
  readonly unlimited: readonly Offer[];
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
    hasCustomer: field(data, 'hasCustomer') === true,
    seatsUsed: num(data, 'seatsUsed'),
    estimates: rows(data, 'estimates').map((row) => ({
      label: str(row, 'label') ?? '',
      moreLikeThis: centsOrNull(field(row, 'moreLikeThis')),
    })),
    unlimited: list(field(data, 'relaxed'), 'models').map((row) => ({
      model: str(row, 'model') ?? '',
      tier: str(row, 'tier') ?? '',
      maxSeconds: centsOrNull(field(row, 'maxSeconds')),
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
  // Top-ups from before plans: kept so their receipts stay readable.
  const receipts = rows(data, 'receipts').map((row) => ({
    id: str(row, 'id') ?? '',
    label: 'Top-up receipt',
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

/** Goes to a Stripe page the API made: Checkout or the Customer Portal. */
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
        <p className="lt-stat-label">{STATUS[plan?.status ?? 'free'] ?? 'Plan'}</p>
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
            This month&rsquo;s credits are used up. Run on an unlimited model, use your own provider keys, upgrade, or wait for {resetDay(usage)}.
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

function Choices({ data, onError }: { readonly data: Overview; readonly onError: (message: string) => void }) {
  const [yearly, setYearly] = useState(true);
  const [busy, setBusy] = useState<string | null>(null);
  async function choose(plan: PlanChoice) {
    setBusy(plan.id);
    try {
      await goTo(CHECKOUT, { plan: plan.id, interval: yearly ? 'yearly' : 'monthly', seats: plan.minSeats });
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
        <h2 id="lt-plans">Choose a plan</h2>
        <label className="lt-cluster">
          <input type="checkbox" checked={yearly} onChange={(event) => setYearly(event.target.checked)} />
          <span>Billed yearly</span>
        </label>
      </div>
      <div className="lt-panel lt-billing-meters">
        {sold.map((plan) => {
          const cents = yearly ? plan.yearlyCents : plan.monthlyCents;
          return (
            <div key={plan.id} className="lt-billing-meter-head">
              <p className="lt-stat-label">
                {plan.name}
                {plan.popular && <span className="lt-badge">Most popular</span>}
              </p>
              <p className="lt-num">
                {cents === null ? '' : `${dollars(cents / 100)} a month${plan.perSeat ? ' a seat' : ''}`}
                {plan.perSeat && `, from ${plan.minSeats} seats`}
              </p>
              <button
                type="button"
                className={plan.popular ? 'lt-btn lt-btn-sm' : 'lt-btn lt-btn-quiet lt-btn-sm'}
                aria-busy={busy === plan.id}
                disabled={busy !== null}
                onClick={() => void choose(plan)}
              >
                Choose {plan.name}
              </button>
            </div>
          );
        })}
        <p className="lt-dim">
          Seats and upgrades change in the billing portal after you subscribe. An upgrade applies now. A downgrade applies at
          the period end. <a href="/pricing">Compare plans</a>.
        </p>
      </div>
    </section>
  );
}

export default function Billing() {
  // Read after mount: the server render has no query string.
  const [outcome, setOutcome] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => setOutcome(checkoutOutcome()), []);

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
  const onFree = data !== null && data !== undefined && (data.usage.plan?.status ?? 'free') === 'free';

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

          <section aria-labelledby="lt-unlimited">
            <div className="lt-section-head">
              <h2 id="lt-unlimited">Unlimited models</h2>
            </div>
            <div className="lt-panel lt-billing-meters">
              {data.unlimited.length === 0 ? (
                <p className="lt-dim">Paid plans run some models without counting them. See the plans.</p>
              ) : (
                <>
                  {data.unlimited.map((offer) => (
                    <div key={offer.model} className="lt-billing-meter-head">
                      <p className="lt-stat-label lt-mono">{offer.model}</p>
                      <p className="lt-num">
                        {offer.tier}
                        {offer.maxSeconds !== null && `, ${offer.maxSeconds} s`}
                      </p>
                    </div>
                  ))}
                  <p className="lt-dim">
                    Relaxed queue, fair use: they run after other jobs and never count. <a href="/terms">Terms</a>.
                  </p>
                </>
              )}
            </div>
          </section>
        </div>
      )}

      {data && !off && data.configured && onFree && <Choices data={data} onError={setError} />}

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
