# Webhooks: the four events, the signature, and what a retry does

Looptake pushes four events to an HTTPS endpoint you own, so nothing has to poll a schedule that runs
for a month.

| Event | Fires when | `data` carries |
| --- | --- | --- |
| `post.published` | A post reached at least one account. | `postId`, `workspaceId`, `status` (`posted` or `partial`), `sandbox`, `targets[]` with the account, its outcome and the post id. |
| `post.failed` | Every target failed. | The same shape, with `status: "failed"` and the reason ViceVox gave on each target. |
| `content.ready` | A render finished and the video exists. | `contentId`, `workspaceId`, `outputUrl`, `thumbnailUrl`, `durationMs`, and `postId` when a post was waiting on it. |
| `usage.threshold` | The team used 80% or 100% of its month's credits. Fires once per threshold per period. | `threshold`, `balance` (credits `used`, `total`, `left`), `plan`, `periodStart`, `periodEnd`. |

`status: "partial"` is a **publication**, not a failure: the video is live on at least one account.
An integration that only reacts to a wholly successful post never hears about the one that
half-worked, which is the case somebody actually needs to be told about.

Subscribe with `POST /webhooks`. The response carries `secret` **once**; it is not readable
afterwards from any endpoint, and a leaked API key cannot recover it.

```bash
curl -X POST https://looptake.com/api/v1/webhooks \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{"url":"https://your-app.example/hooks/looptake","events":["post.published","post.failed"]}'
```

## The request we send

```
POST /hooks/looptake HTTP/1.1
Content-Type: application/json
Looptake-Event: post.published
Looptake-Delivery: 5b0d6f0a-6e0a-4a3e-8f2f-0d7a2d0e9b11
Looptake-Signature: t=1786694400,v1=8f2a…64 hex characters…

{"id":"5b0d6f0a-…","event":"post.published","createdAt":"2026-08-13T09:00:00Z","data":{…}}
```

`id` in the body is the same value as `Looptake-Delivery`. Deduplicate on either.

## Verifying the signature

`v1` is HMAC-SHA-256 over the literal string `<t>.<raw body>`, keyed with your signing secret, hex
encoded. **Verify against the raw bytes**, before any JSON parsing: a parse-and-re-serialise round
trip reorders keys and the MAC will not match.

```python
import hashlib, hmac, time

def verify(raw_body: bytes, header: str, secret: str, tolerance: int = 300) -> bool:
    parts = dict(p.split("=", 1) for p in header.split(",") if "=" in p)
    timestamp, received = parts.get("t"), parts.get("v1")
    if not timestamp or not received:
        return False
    # Reject an old timestamp *before* comparing. The MAC covers `t`, so a captured delivery
    # cannot be replayed with a fresh one — but only if you actually check it.
    if abs(time.time() - int(timestamp)) > tolerance:
        return False
    expected = hmac.new(
        secret.encode(), f"{timestamp}.".encode() + raw_body, hashlib.sha256
    ).hexdigest()
    return hmac.compare_digest(expected, received)
```

```js
import { createHmac, timingSafeEqual } from 'node:crypto';

export function verify(rawBody, header, secret, toleranceSeconds = 300) {
  const parts = Object.fromEntries(
    header.split(',').map((p) => p.split('=', 2)).filter((p) => p.length === 2),
  );
  const { t, v1 } = parts;
  if (!t || !v1) return false;
  if (Math.abs(Date.now() / 1000 - Number(t)) > toleranceSeconds) return false;
  const expected = createHmac('sha256', secret)
    .update(`${t}.`)
    .update(rawBody)          // Buffer, not the parsed object.
    .digest('hex');
  const a = Buffer.from(expected, 'hex');
  const b = Buffer.from(v1, 'hex');
  return a.length === b.length && timingSafeEqual(a, b);
}
```

Three rules, each of which has a failure behind it:

1. **Compare in constant time.** `===` returns at the first differing byte, and the timing
   difference is measurable across a network for a long enough series of requests.
2. **Check the timestamp.** The MAC covers `t`, so an attacker cannot move it — but a signature
   that is valid forever is still valid forever if you never look at the age. Five minutes is the
   tolerance we design for.
3. **Use the raw body.** Not a re-serialised object, not a pretty-printed one.

## Delivery semantics

**At-least-once, not exactly-once.** A worker that dies after the POST left the process but before
the outcome was recorded sends that event again on the next attempt. There is no arrangement of
writes on our side that removes this: the acknowledgement travels over a network we do not own.
Deduplicate on `Looptake-Delivery`, which is stable across every attempt at one event.

| Your response | What we do |
| --- | --- |
| `2xx` | Delivered. The endpoint's failure streak resets. |
| `429` | Retried. You asked for later, not never. |
| `5xx` | Retried. |
| No response — timeout, refused connection, DNS | Retried. |
| Any other `4xx` | **Terminal.** Not retried. |
| `3xx` | Terminal. We follow no redirects; an endpoint that moved has to be re-registered. |

A `4xx` is terminal because a retry sends the *same bytes* to the same endpoint, which refuses them
identically. Six copies of one rejection in your log is the only thing repeating would buy.

Retries are bounded: **six attempts** over roughly five minutes, at an exponential backoff with
jitter. Every attempt is recorded — its status, its latency and its transport error — and
`GET /webhooks` returns the last five deliveries per endpoint with the whole attempt log behind
each one. That is where to look first when deliveries stop.

**We wait ten seconds** for your endpoint, then treat the attempt as a retriable failure. Acknowledge
first and do the work afterwards; a handler that renders a page before answering is a handler that
will start timing out under load, and the latency in the attempt log is the warning.

**Ten consecutive undelivered events disable an endpoint.** `GET /webhooks` then reports
`status: "disabled"` with `disabledAt` and a `disabledReason` in words. The next successful
delivery clears the streak and re-enables it, so an endpoint that comes back works again without
anybody having to notice it was ever off.

## Reading the history

```bash
curl https://looptake.com/api/v1/webhooks -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "id": "ae7ede5e-9f5a-42a3-8901-40b74b2130af",
  "url": "https://your-app.example/hooks/looptake",
  "events": ["post.published", "post.failed"],
  "status": "active",
  "failureCount": 0,
  "disabledAt": null,
  "disabledReason": null,
  "deliveries": [
    {
      "id": "5b0d6f0a-6e0a-4a3e-8f2f-0d7a2d0e9b11",
      "event": "post.published",
      "status": "delivered",
      "attempts": 2,
      "responseStatus": 200,
      "error": null,
      "attemptLog": [
        { "at": "2026-08-13T09:00:00Z", "status": 503, "latencyMs": 87, "error": "the endpoint answered 503" },
        { "at": "2026-08-13T09:00:12Z", "status": 200, "latencyMs": 41 }
      ]
    }
  ]
}
```

`status` on the endpoint is three-valued: `active`, `paused` (you switched it off) and `disabled`
(we did, and `disabledReason` says why).

## House rules

- One endpoint per URL per team. Creating the same URL twice returns a `409`, not a second
  subscription, so you do not receive every event twice.
- HTTPS only. An event carries post ids and captions, and a plain-HTTP endpoint puts them on the
  wire in clear.
- `workspaceId` on a subscription narrows it to one brand. Leaving it off receives events from
  every workspace, which is what an agency with one endpoint wants.
- Deliveries are not sent to `localhost`, to a private address, or to a cloud metadata address —
  the host is re-resolved and re-checked on every attempt, not only at subscription time.
