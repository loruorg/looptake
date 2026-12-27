/** The UGC rate calculator: a creator's quote from their own hours, rights and fees. */

export interface UgcJob {
  readonly videos: number;
  readonly hoursPerVideo: number;
  readonly hourlyRate: number;
  /** Percent of the labour for each month of paid use. */
  readonly usagePercent: number;
  readonly usageMonths: number;
  /** Percent of the labour, once. */
  readonly rushPercent: number;
  /** Props, travel and samples, for the whole job. */
  readonly expenses: number;
}

export interface UgcQuote {
  readonly labour: number;
  readonly usage: number;
  readonly rush: number;
  readonly expenses: number;
  readonly total: number;
  readonly perVideo: number;
}

const cents = (value: number) => Math.round(value * 100) / 100;

export function ugcQuote(job: UgcJob): UgcQuote {
  const labour = cents(job.videos * job.hoursPerVideo * job.hourlyRate);
  const usage = cents((labour * job.usagePercent * job.usageMonths) / 100);
  const rush = cents((labour * job.rushPercent) / 100);
  const total = cents(labour + usage + rush + job.expenses);
  return { labour, usage, rush, expenses: job.expenses, total, perVideo: job.videos > 0 ? cents(total / job.videos) : 0 };
}

/** The quote as text for a mail, with the lines that are not zero. `money` writes an amount. */
export function quoteText(job: UgcJob, quote: UgcQuote, money: (value: number) => string): string {
  const count = `${job.videos} UGC ${job.videos === 1 ? 'video' : 'videos'}`;
  const months = `${job.usageMonths} ${job.usageMonths === 1 ? 'month' : 'months'}`;
  return [
    `${count}: ${money(quote.labour)}`,
    quote.usage > 0 && `Paid usage, ${months}: ${money(quote.usage)}`,
    quote.rush > 0 && `Rush fee: ${money(quote.rush)}`,
    quote.expenses > 0 && `Expenses: ${money(quote.expenses)}`,
    `Total: ${money(quote.total)}`,
  ]
    .filter(Boolean)
    .join('\n');
}
