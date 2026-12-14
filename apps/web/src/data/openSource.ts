/**
 * The self-host facts the site states: the image, the quick start and where the guide is. The
 * quick start matches the self-host guide; the guide link points at it once it is in the docs,
 * and at the README on GitHub until then.
 */
import { DOCS, docHref } from './docs';
import { GITHUB_URL } from './nav';

export const IMAGE = 'loruorg/looptake';
export const COMPOSE_URL = 'https://raw.githubusercontent.com/loruorg/looptake/main/docker-compose.yml';
export const LICENSE = 'AGPL-3.0';

export const QUICK_START = `mkdir looptake && cd looptake
curl -O ${COMPOSE_URL}
docker compose up -d
# open http://localhost:8080 and sign up: the first account is the admin`;

export const GUIDE_HREF = DOCS.some((d) => d.slug === 'self-host') ? docHref('self-host') : `${GITHUB_URL}#readme`;
