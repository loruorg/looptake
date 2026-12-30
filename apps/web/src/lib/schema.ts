/** JSON-LD: one @graph per page. Every claim here must also appear in the page text. */
import {
  COMPANY_NAME,
  SITE_ORIGIN,
  SITE_NAME,
  SITE_TAGLINE,
  SITE_DESCRIPTION,
  SOCIAL_PROFILES,
  SUPPORT_CONTACT_EMAIL,
  FOUNDED_YEAR,
  ORGANIZATION_LOGO,
} from './site';
import { CLOUD_PLANS } from '../data/cloudPlans';
import { LOCALES, LOCALE_INFO } from '../i18n/locales';
import { plain } from './prose';

/** Stable node ids. Referenced across pages, so they are constants rather than literals. */
const ORG_ID = `${SITE_ORIGIN}/#organization`;
const SITE_ID = `${SITE_ORIGIN}/#website`;

export function graph(nodes: object[]): object {
  return { '@context': 'https://schema.org', '@graph': nodes };
}

/** Absolute URL from a site path. The root has no trailing slash, to match the canonical. */
export function abs(path: string): string {
  const href = new URL(path, SITE_ORIGIN).href;
  return href === `${SITE_ORIGIN}/` ? SITE_ORIGIN : href;
}

export function organizationSchema(): object {
  return {
    '@type': 'Organization',
    '@id': ORG_ID,
    name: SITE_NAME,
    legalName: COMPANY_NAME,
    url: SITE_ORIGIN,
    description: SITE_TAGLINE,
    foundingDate: String(FOUNDED_YEAR),
    logo: abs(ORGANIZATION_LOGO),
    ...(SOCIAL_PROFILES.length ? { sameAs: [...SOCIAL_PROFILES] } : {}),
    contactPoint: {
      '@type': 'ContactPoint',
      contactType: 'customer support',
      email: SUPPORT_CONTACT_EMAIL,
      availableLanguage: 'English',
    },
  };
}

export function websiteSchema(): object {
  return {
    '@type': 'WebSite',
    '@id': SITE_ID,
    url: SITE_ORIGIN,
    name: SITE_NAME,
    description: SITE_DESCRIPTION,
    publisher: { '@id': ORG_ID },
    inLanguage: LOCALES.map((lang) => LOCALE_INFO[lang].tag),
  };
}

/**
 * The product node, with one Offer per Cloud plan and billing interval that has a list price:
 * monthly, and yearly billed as twelve months. Business plans are priced per seat.
 */
export function softwareApplicationSchema(): object {
  return {
    '@type': 'SoftwareApplication',
    '@id': `${SITE_ORIGIN}/#software`,
    name: SITE_NAME,
    description: SITE_DESCRIPTION,
    url: SITE_ORIGIN,
    applicationCategory: 'MultimediaApplication',
    applicationSubCategory: 'AI video production studio',
    operatingSystem: 'Web, Linux (Docker)',
    license: 'https://www.gnu.org/licenses/agpl-3.0.html',
    publisher: { '@id': ORG_ID },
    offers: CLOUD_PLANS.flatMap((plan) => {
      if (plan.monthly === null || plan.yearly === null) return [];
      const unit = plan.audience === 'business' ? 'seat' : 'account';
      const offer = (interval: 'monthly' | 'yearly', price: number, duration: 'P1M' | 'P1Y') => ({
        '@type': 'Offer',
        name: `Looptake ${plan.name}, ${interval}`,
        price: price.toFixed(2),
        priceCurrency: 'USD',
        priceSpecification: {
          '@type': 'UnitPriceSpecification',
          price: price.toFixed(2),
          priceCurrency: 'USD',
          billingDuration: duration,
          unitText: unit,
        },
        url: abs('/pricing'),
        availability: 'https://schema.org/InStock',
      });
      return plan.monthly === 0
        ? [offer('monthly', 0, 'P1M')]
        : [offer('monthly', plan.monthly, 'P1M'), offer('yearly', plan.yearly * 12, 'P1Y')];
    }),
  };
}

export interface FaqEntry {
  readonly q: string;
  /** Plain text. The inline-link grammar `[words](/path)` is allowed and flattened in the schema. */
  readonly a: string;
}

/** FAQPage. Render the same entries with FaqList so page and graph match. */
export function faqSchema(entries: readonly FaqEntry[]): object {
  return {
    '@type': 'FAQPage',
    mainEntity: entries.map((e) => ({
      '@type': 'Question',
      name: plain(e.q),
      acceptedAnswer: { '@type': 'Answer', text: plain(e.a) },
    })),
  };
}

export interface Crumb {
  readonly name: string;
  readonly href: string;
}

/** BreadcrumbList. Home is prepended. */
export function breadcrumbSchema(crumbs: readonly Crumb[]): object {
  const all = [{ name: 'Home', href: '/' }, ...crumbs];
  return {
    '@type': 'BreadcrumbList',
    itemListElement: all.map((c, i) => ({
      '@type': 'ListItem',
      position: i + 1,
      name: c.name,
      item: abs(c.href),
    })),
  };
}

export interface ArticleMeta {
  readonly title: string;
  readonly description: string;
  readonly path: string;
  /** ISO date. */
  readonly published: string;
  readonly modified?: string;
  readonly image?: string;
  readonly wordCount?: number;
  readonly keywords?: readonly string[];
}

export function blogPostingSchema(meta: ArticleMeta): object {
  return {
    '@type': 'BlogPosting',
    '@id': `${abs(meta.path)}#article`,
    headline: meta.title,
    description: meta.description,
    url: abs(meta.path),
    datePublished: meta.published,
    dateModified: meta.modified ?? meta.published,
    author: { '@id': ORG_ID },
    publisher: { '@id': ORG_ID },
    isPartOf: { '@id': SITE_ID },
    mainEntityOfPage: abs(meta.path),
    inLanguage: 'en-US',
    ...(meta.image ? { image: abs(meta.image) } : {}),
    ...(meta.wordCount ? { wordCount: meta.wordCount } : {}),
    ...(meta.keywords?.length ? { keywords: meta.keywords.join(', ') } : {}),
  };
}

/** For long guides that are not dated blog entries. */
export function articleSchema(meta: ArticleMeta): object {
  return { ...blogPostingSchema(meta), '@type': 'Article' };
}

export interface ListItemEntry {
  readonly name: string;
  readonly href: string;
  readonly description?: string;
}

/** ItemList, for roundups and hub indexes. Descriptions are flattened like FAQ answers. */
export function itemListSchema(items: readonly ListItemEntry[], name: string): object {
  return {
    '@type': 'ItemList',
    name,
    numberOfItems: items.length,
    itemListElement: items.map((item, i) => ({
      '@type': 'ListItem',
      position: i + 1,
      name: item.name,
      url: abs(item.href),
      ...(item.description ? { description: plain(item.description) } : {}),
    })),
  };
}

export interface DefinedTermEntry {
  readonly name: string;
  readonly description: string;
  /** The anchor on the page. */
  readonly id: string;
}

/** DefinedTermSet, for the glossary. Descriptions are flattened like FAQ answers. */
export function definedTermSetSchema(name: string, path: string, terms: readonly DefinedTermEntry[]): object {
  return {
    '@type': 'DefinedTermSet',
    '@id': `${abs(path)}#terms`,
    name,
    url: abs(path),
    hasDefinedTerm: terms.map((term) => ({
      '@type': 'DefinedTerm',
      name: term.name,
      description: plain(term.description),
      url: `${abs(path)}#${term.id}`,
    })),
  };
}

export interface HowToStep {
  readonly name: string;
  readonly text: string;
}

/** HowTo. Description and step text are flattened; step names are not. */
export function howToSchema(name: string, description: string, steps: readonly HowToStep[]): object {
  return {
    '@type': 'HowTo',
    name,
    description: plain(description),
    step: steps.map((s, i) => ({
      '@type': 'HowToStep',
      position: i + 1,
      name: s.name,
      text: plain(s.text),
    })),
  };
}

/** A generic page node, for pages with no richer type that still want a title in the graph. */
export function webPageSchema(title: string, description: string, path: string): object {
  return {
    '@type': 'WebPage',
    '@id': `${abs(path)}#page`,
    url: abs(path),
    name: title,
    description,
    isPartOf: { '@id': SITE_ID },
    about: { '@id': ORG_ID },
    inLanguage: 'en-US',
  };
}

/** A free tool page, with an explicit zero-price offer. */
export function toolSchema(name: string, description: string, path: string): object {
  return {
    '@type': 'WebApplication',
    '@id': `${abs(path)}#tool`,
    name,
    description,
    url: abs(path),
    applicationCategory: 'MultimediaApplication',
    operatingSystem: 'Web',
    browserRequirements: 'Requires JavaScript.',
    publisher: { '@id': ORG_ID },
    offers: {
      '@type': 'Offer',
      price: '0',
      priceCurrency: 'USD',
    },
  };
}
