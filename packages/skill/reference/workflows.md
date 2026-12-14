# Four workflows, end to end

Every example assumes `LOOPTAKE_API_KEY` is set and `BASE=https://looptake.com/api/v1`. Field-level
detail for any endpoint is in `api.md`; error handling is in `errors.md`.

The ids used here are the ones from the API registry's own examples, so a response you see in
`api.md` lines up with the step that produced it.

---

## 0. The opening move, common to all four

```bash
curl "$BASE/me" -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```json
{
  "success": true,
  "data": {
    "team": { "id": "e7293116-fd57-4456-8da0-032f4976145f", "name": "Northwind Labs" },
    "usage": { "billing": "plans", "plan": { "id": "plus", "name": "Plus", "status": "active" }, "period": { "start": "2026-08-01T00:00:00Z", "end": "2026-09-01T00:00:00Z" }, "balance": { "used": 825, "total": 2200, "left": 1375 }, "parallelJobs": 4 },
    "defaultWorkspace": { "id": "91e14cbf-2c80-4b3b-a6bf-776bbde6b54c", "name": "Northwind", "websiteUrl": "https://northwind.example" },
    "key": { "id": "d81ed241-9404-4a1a-8864-242ecc540416", "name": "CI publisher", "scopes": ["generations:read", "generations:write", "posts:read", "posts:write"] }
  }
}
```

Three things to take from it, every time:

1. **`key.scopes`** — plan only what these allow. The key above cannot create an influencer
   (`influencers:write` is absent), so workflow 3 is impossible with it and saying so now costs
   nothing.
2. **`usage.balance`** — the month's credits: used, total and left. `GET /usage` adds the credits
   of a few common jobs and about how many more fit. Turbo video and the plan's unlimited models
   take no credits.
3. **`defaultWorkspace.id`** — the brand you are writing for. Pass `workspaceId` explicitly as soon
   as a team has more than one (`GET /workspaces`).

If the brand context is stale — the site was repositioned, prices changed — rebuild it before
generating anything, because every suggestion is written from it:

```bash
curl -X POST "$BASE/brand/analyze" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" -H "Content-Type: application/json" \
  -d '{ "url": "https://northwind.example" }'
```

That answers `202`. Poll `GET /workspaces/91e14cbf-2c80-4b3b-a6bf-776bbde6b54c` until `brandContext.refreshedAt` moves past
the time of your call, then read the context back — `identity`, `audience`, `tone`, `valueProps`,
`contentAngles`, `keywords` — and write from what is in it. Nothing you script should assert
something this object does not support.

---

## 1. Generate and publish one post

The whole loop, cheapest path: a Turbo format, almost nothing of the plan, one human approval.

### 1.1 Find out where it can publish

```bash
curl "$BASE/accounts" -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

Every account is connected through ViceVox: `platform` is `vicevox` and `vicevoxPlatform` is the
network. The `id` of each account goes under `selectedAccounts.vicevox`. Check `status` now:
`connected` is fine, `expired` or `revoked` will not reject the post — it will fail that one target
at publish time and land the post as `partial`. If the only TikTok account is not connected, say so
and stop: the user reconnects it in the web app with a ViceVox API key.

### 1.2 Generate suggestions — free, so ask for several

```bash
curl -X POST "$BASE/generations" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" -H "Content-Type: application/json" \
  -d '{ "count": 10, "format": "walloftext", "prompt": "the cost of a stockout, for shop owners" }'
```

One request, ten suggestions, a little of the plan — and it costs one of the ten requests the
`/generations` bucket allows per 300 seconds. Ten separate calls for one suggestion each would buy
the same output and exhaust the window.

Each suggestion carries `caption` (on-screen), `postCaption` (the post text), `hashtags`,
`why` (the rationale), `angle` and `score`, a 0–100 hook score. Read them. Pick on the strength of
the hook and the fit with the brand, not on the score alone — the score ranks, it does not judge.

Each also carries `review`, the brand-safety verdict: `pass`, `flagged`, or `withheld`. A
`withheld` suggestion **cannot be accepted** — `/accept` and `POST /posts` both answer `409`
`conflict` — and `review.findings` names the phrase that caused it. Do not retry the accept; it
will never succeed. Either pick another suggestion from the batch, or fix the phrase and post the
corrected copy as `deck` + `format`. `flagged` accepts normally and is worth showing the user
before you publish it under their brand.

Omit `format` to let the mix be chosen from the brand context. Pin it when the user asked for a
specific look, or when you want ten variations of one thing to choose between.

To see the deck before committing:

```bash
curl "$BASE/generations/6522d1ec-2c11-4d3a-b078-6f6cfe9f217b" -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

That adds the full deck — ratio, slides, text boxes in normalised `0..1` geometry, captions. You
may edit it and post the edited object as `deck` + `format`; what you send is what renders. Note
that this GET spends one of the ten requests in the generations window, so read the one you chose,
not all ten.

### 1.3 Post it — with an idempotency key, as a draft

```bash
KEY=$(uuidgen)
curl -X POST "$BASE/posts" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" -H "Content-Type: application/json" \
  -H "Idempotency-Key: $KEY" \
  -d '{
    "suggestionId": "6522d1ec-2c11-4d3a-b078-6f6cfe9f217b",
    "selectedAccounts": { "vicevox": ["ff9d429b-07c5-4320-a98c-ac6e1791b828", "1c74c860-000b-4136-88a7-a17f31019346"] },
    "schedule": "draft",
    "scheduledTime": "2026-09-01T15:00:00Z",
    "timezone": "Europe/Lisbon"
  }'
```

- `suggestionId` accepts the suggestion and posts it in one call — no separate accept needed. Use
  `POST /generations/{id}/accept` only when you want the `contentId` for something else first.
- `schedule: "draft"` saves the post and publishes nothing. When the user approves,
  `POST /posts/{id}/publish` releases it to its `scheduledTime`. Keep drafts until the user has seen
  a batch they approve of and has told you to publish directly.
- The `Idempotency-Key` is generated once and reused on every retry of *this* call. A fresh uuid on
  retry is how a post goes out twice.
- Publishing uses nothing of the plan. The only thing being spent here is the saved-post quota.

`201` means it is saved. `202` means the video still has to render, and the body carries
`statusUrl`.

### 1.4 Poll to a terminal state

```bash
curl "$BASE/posts/973821cf-5cc7-44f7-8795-e68da31c59ef" -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

Every 5 seconds, no faster — `GET /posts/{id}` shares the 60-per-300s bucket with `POST /posts`.
Keep going while `status` is `scheduled` (for an imminent post) or `publishing`. Stop at `posted`,
`partial`, `completed` or `failed`, and stop immediately if `renderStatus` is `failed`.

If the post is scheduled for next Tuesday, do not poll at all: report the time and either check
back later or register a webhook.

```bash
curl -X POST "$BASE/webhooks" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" -H "Content-Type: application/json" \
  -d '{ "url": "https://northwind.example/hooks/looptake", "events": ["post.published", "post.failed"] }'
```

The signing secret is in that response and nowhere else, ever again.

### 1.5 Report

Say what was created, which accounts it goes to, when it publishes, and that it is a draft awaiting
their approval. If any target came back `partial`, name the account and the reason from
`targets[].error` — usually a ViceVox key that no longer works, which the user fixes by
reconnecting the account in the web app, after which the fix is a **new post for that target
only**.

**Where this goes wrong:** posting without `Idempotency-Key`; polling `GET /generations/{id}` in a
loop and exhausting a 10-request window; publishing without asking; sending both
`suggestionId` and `videoUrl` and being surprised which one won (the first in the resolution order:
`suggestionId` → `contentId` → `deck` → `videoUrl`/`images`).

---

## 2. Run a month-long automation

Four calls, in this order, and the order is the point: **draft → generate → review → launch**. A
month of content should not begin publishing while someone is still reading about it.

### 2.1 Create the draft

```bash
curl -X POST "$BASE/automations" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" -H "Content-Type: application/json" \
  -d '{
    "name": "September daily",
    "cadence": {
      "postsPerDay": 1,
      "days": 30,
      "startDate": "2026-09-01",
      "times": ["15:00"],
      "timezone": "Europe/Lisbon"
    },
    "selectedAccounts": { "vicevox": ["ff9d429b-07c5-4320-a98c-ac6e1791b828"] },
    "settings": { "formats": ["walloftext", "slideshow"], "mentionBusiness": true }
  }'
```

- Status comes back `draft`. Nothing has been generated and nothing is scheduled.
- `times` has one entry per post per day: `postsPerDay: 2` wants two times.
- Launch publishes for real, 30 times, unattended — only after the user has read the queue and
  asked for that.
- `settings.formats` restricted to Turbo formats keeps a 30-day run nearly free. A Studio format
  in the mix uses the plan once per slot; check `GET /usage` first and say the share out loud
  before generating.
- Only `draft` automations can be edited (`PATCH /automations/{id}`). Once it has generated, editing
  is a `409` and the answer is to cancel and create a new one.

### 2.2 Fill it

```bash
curl -X POST "$BASE/automations/4ecde50a-7af3-43b9-b66e-a36422c7e51f/generate" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

`202`, with `slots` (how many posts it will write) and a `statusUrl`. The automation moves
`draft → generating → review`. Poll `GET /automations/4ecde50a-7af3-43b9-b66e-a36422c7e51f` — it is in the 600/300s bucket,
so every 5 seconds is comfortable — until the status leaves `generating`. Terminal for this poll:
`review`, or `cancelled` if someone cancelled the run mid-generation.

Nothing is published by this call, and no post is scheduled yet.

### 2.3 Review the queue

```bash
curl "$BASE/automations/4ecde50a-7af3-43b9-b66e-a36422c7e51f/posts?limit=100" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

These posts are deliberately excluded from `GET /generations` — an automation holds hundreds and
they belong to its own review queue — so this is the only way to read them.

Read the batch as a batch. What to look for, and what to tell the user before they approve:

- Repetition: thirty posts that make the same claim thirty ways is a month of one post.
- Any claim not supported by the brand context. Fix it here, not after it has published thirty
  times. If a script asserts a number, a guarantee or a comparison the website does not make, it
  does not go out.
- Any script that speaks as a named customer or a real person. A presenter is a presenter.
- Cadence sanity: the times are in the workspace timezone, and `GET /calendar?from=…&to=…` shows
  the same posts grouped by local day, which is a faster read than 30 rows.

Present a summary and a handful of examples, and ask for approval. This is the human gate the
four-call shape exists to create.

### 2.4 Launch

```bash
KEY=$(uuidgen)
curl -X POST "$BASE/automations/4ecde50a-7af3-43b9-b66e-a36422c7e51f/launch" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" -H "Idempotency-Key: $KEY"
```

This is the call that schedules the month, so it honours `Idempotency-Key`: a retry after a timeout
replays the stored response instead of scheduling thirty posts a second time. The response reports
`scheduled` (how many) and `firstPostAt`.

Only from `review`. Launching a draft is a `409`.

### 2.5 Afterwards

- `POST /automations/{id}/extend` with `{"days": 14}` adds days at the same rhythm and generates the
  new slots — that is how a run becomes continuous instead of ending in a gap. It answers `202`;
  poll the automation again.
- `POST /automations/{id}/cancel` cancels the run and every post it scheduled that has not published
  yet. Posts that already went out are left alone; unpublishing is not something an API can
  promise.
- `GET /automations/{id}` carries `counts` — `generated`, `scheduled`, `posted`, `failed` — which is
  the one-line status for a running month.
- Register the `post.published` and `post.failed` webhooks. Nothing should poll a schedule that runs
  for thirty days.

**Where this goes wrong:** launching before anyone reviewed;
a Studio format in `settings.formats` using most of the month; editing after generate
and getting a 409; forgetting `timezone` and scheduling a month of posts at 15:00 UTC.

---

## 3. Create an AI influencer and render a talking-head video

This one uses a real share of the month. Say it before you spend it.

### 3.1 Say what the portrait is — this decides everything below

`POST /influencers` asks one question before it asks anything else: is `imageUrl` a wholly invented
character, or a likeness of a real human being?

`subject` is optional in the schema and decisive in effect. **A body with no `subject` is read as
`real_person`**, and a `real_person` with no `consent` block is refused with `400 invalid_input`
before anything is charged. Omitting the field does not skip the question — it answers it the
strict way. Do not reach for `"synthetic"` to make the 400 go away: that is an assertion about the
photograph, and making it on the user's behalf is the one thing this control exists to prevent.
Ask them which it is.

**A wholly invented character** — nothing else is needed:

```bash
KEY=$(uuidgen)
curl -X POST "$BASE/influencers" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" -H "Content-Type: application/json" \
  -H "Idempotency-Key: $KEY" \
  -d '{
    "name": "Nova",
    "imageUrl": "https://cdn.example.com/nova.jpg",
    "subject": "synthetic",
    "description": "Shop owner turned operations nerd.",
    "niche": "retail",
    "tags": ["retail", "operations"]
  }'
```

**A real person** — lodge the release first, then attest to it. `POST /influencers/consent-artefacts`
returns the `id` that `consent.artefact` names; the object is read once to record its SHA-256, so an
id whose upload never happened is refused rather than attached to an attestation:

```bash
curl -X POST "$BASE/influencers/consent-artefacts" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" -H "Content-Type: application/json" \
  -d '{ "kind": "written_release", "filename": "release.pdf", "bytes": 184320 }'

KEY=$(uuidgen)
curl -X POST "$BASE/influencers" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" -H "Content-Type: application/json" \
  -H "Idempotency-Key: $KEY" \
  -d '{
    "name": "Mara",
    "imageUrl": "https://cdn.example.com/mara.jpg",
    "subject": "real_person",
    "consent": {
      "subjectName": "Mara Okonkwo",
      "statement": "Signed likeness release, worldwide, 12 months, on file.",
      "artefact": {
        "id": "3f8a6c21-0d94-4f7a-9c62-51a0b7e4d8f3",
        "filename": "release.pdf",
        "kind": "written_release"
      }
    },
    "description": "Shop owner turned operations nerd.",
    "niche": "retail",
    "tags": ["retail", "operations"]
  }'
```

`statement` is your own words for what the subject agreed to. Recording an attestation is not
verification: nothing here contacts the person in the photograph, so the sentence has to be true
because the user knows it is, not because the API accepted it. `consentStatus` comes back
`attested` for a real person and `not_required` for a synthetic one.

`imageUrl` is the reference portrait every later render is built from. Before using one, confirm the
user has the right to it: a real person's likeness needs their permission, and "I found it online"
is not permission. A generated or licensed portrait is the safe default.

Withdrawal is `POST /influencers/{id}/consent` with `action: "withdraw"`. Read its note before you
offer it: a withdrawal does not stop automations that are already launched — they keep publishing
this likeness on their own timetable until each one is cancelled with `POST /automations/{id}/cancel`.

The response carries `voiceId`. The character is reusable from here — later videos use the plan
per second, not per character. A failed preview uses nothing.

### 3.2 Write the script, then price it

A video uses the plan **per second of finished video**. Ask `POST /models/quote` for the share
before the call and put it in front of the user. On a small plan, a 45-second read can be most of
the month. Shorter is usually better anyway:
the script should say one thing.

Write it from the brand context. It may state what the product does. It may not invent a statistic,
a testimonial or a customer. Mara is a presenter — never "Mara, a Northwind customer".

### 3.3 Render — 202, then poll

```bash
KEY=$(uuidgen)
curl -X POST "$BASE/influencers/d076f17e-4529-48a3-b5fe-860bc329c5b4/videos" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" -H "Content-Type: application/json" \
  -H "Idempotency-Key: $KEY" \
  -d '{
    "script": "A stockout does not cost you one sale. It costs you the customer who came for it.",
    "language": "en",
    "duration": 12
  }'
```

The response holds the video's share of the month and gives `statusUrl`.

```bash
curl "$BASE/videos/08363fcd-f524-4126-b68d-fd64f2f9c09e" -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

Poll every 2–5 seconds; this is in the 600/300s bucket. Keep going while `queued` or `processing`.
Terminal: `ready` — with `videoUrl` and `thumbnailUrl` — or `failed`, which releases what it
held automatically. Do not count a failed render in your summary, and do not retry a failed render
without saying it will use the plan again.

### 3.4 Publish it from the influencer's own accounts

```bash
curl "$BASE/accounts?ownerType=influencer" -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

```bash
KEY=$(uuidgen)
curl -X POST "$BASE/posts" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" -H "Content-Type: application/json" \
  -H "Idempotency-Key: $KEY" \
  -d '{
    "videoUrl": "https://cdn.looptake.com/08363fcd-f524-4126-b68d-fd64f2f9c09e/video.mp4",
    "thumbnailUrl": "https://cdn.looptake.com/08363fcd-f524-4126-b68d-fd64f2f9c09e/thumb.jpg",
    "selectedAccounts": { "vicevox": ["1c561cb8-4ea0-4fed-84af-bf13a6efe8e9"] },
    "ownerType": "influencer",
    "influencerId": "d076f17e-4529-48a3-b5fe-860bc329c5b4",
    "schedule": "draft"
  }'
```

`ownerType: "influencer"` requires `influencerId`, and the accounts in `selectedAccounts` must be
that influencer's. The video is fetched into Looptake's storage first, so this is a `202`; release
the draft with `POST /posts/{id}/publish` when the user approves.

### 3.5 The alternative: the content studio

For a presenter you do not need to keep, the `POST /content/*` endpoints render one piece
for a flat share of the plan — often less than a long talking-head video, and there are formats an
influencer cannot do: `character-swap`, `green-screen-mobile` (presenter beside your app screen),
`hook-demo` (a hook clip stitched onto real product footage), `product-spokesperson`.

```bash
KEY=$(uuidgen)
curl -X POST "$BASE/content/talking-head" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY" -H "Content-Type: application/json" \
  -H "Idempotency-Key: $KEY" \
  -d '{ "script": "Your reorder point is a guess until you know three numbers. Here they are.", "duration": 20, "captionOverlay": true }'
```

All fourteen answer `202` with a `contentId` and a `statusUrl`. Poll `GET /content/{id}` until
`renderStatus` is `ready` or `failed`, then either post it with `contentId` or fetch the file with
`GET /content/{id}/download` — which answers `409` while the media does not exist yet, meaning
"render started, come back in five seconds". See `errors.md`.

Leave `captionOverlay` on. Most short-form is watched muted.

**Where this goes wrong:** rendering 45 seconds without telling the user what share of the month it takes; using a
real person's photo as `imageUrl`; scripting the presenter as a customer; retrying a 202 render
because it "seemed stuck" instead of polling; posting from brand accounts with
`ownerType: "influencer"`.

---

## 4. Read performance back and act on it

The loop only closes if the next batch knows what the last one did.

### 4.1 The window

```bash
curl "$BASE/analytics/overview?window=28d" -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

`totals` and `previous` come back together, so a change is a subtraction rather than a second
request. Report the movement, not just the level: views, followers and clicks against the previous
28 days.

### 4.2 The rows

```bash
curl "$BASE/analytics/posts?sort=views&order=desc&limit=20" \
  -H "Authorization: Bearer $LOOPTAKE_API_KEY"
```

One row per post per account, with `format`, `angle`, `views`, `likes`, `comments`, `shares`,
`saves`, and — for posts that carried an attribution link — `clicks`. `signups` is always `null`:
the signup happens on the customer's own site, and nothing Looptake stores can see it. Do not report
it as zero.

Read it as evidence about **angles and formats**, not about individual posts:

- Group by `angle` and by `format` before drawing a conclusion. One post at 48,000 views is noise;
  four posts on the same angle all above the median is a signal.
- `saves` and `shares` predict reach better than `likes`. `clicks` is the only column that connects
  a video to the business; the step after the click is on the customer's own analytics.
- Sort by `clicks` as well as `views`. The two orderings disagree more often than not, and the
  disagreement is the finding: the post that travelled is rarely the post that sold.
- A post is not underperforming on its publication day. Compare like ages.

### 4.3 Act

Four moves, in rough order of cost:

1. **More of the angle that worked.** Feed it back as the prompt — generation is free:

   ```bash
   curl -X POST "$BASE/generations" \
     -H "Authorization: Bearer $LOOPTAKE_API_KEY" -H "Content-Type: application/json" \
     -d '{ "count": 10, "prompt": "more like: the cost of one stockout — it out-performed everything else by 3x on saves" }'
   ```

2. **A/B the hook that landed.** `POST /generations/{id}/variants` rewrites only the hook and keeps
   the angle, deck, format and hashtags, so the variants differ by the one line that has to stop the
   scroll. Each is a suggestion with its own id and its own score.

   ```bash
   curl -X POST "$BASE/generations/6522d1ec-2c11-4d3a-b078-6f6cfe9f217b/variants" \
     -H "Authorization: Bearer $LOOPTAKE_API_KEY" -H "Content-Type: application/json" \
     -d '{ "count": 3 }'
   ```

3. **Ride a trend, if it is fresh.** `GET /trends?platform=tiktok&kind=sound` — sounds, formats,
   topics and hashtags, refreshed daily. Check `observedAt`: a trend read a week late is a trend you
   are following rather than riding. Remember this endpoint is metered in the tight generations
   bucket.

4. **Extend or replace the automation.** A launched run that is working takes
   `POST /automations/{id}/extend`. A run whose angles are not landing takes
   `POST /automations/{id}/cancel` — which keeps what already published — and a new draft built from
   what the analytics said.

Finally, close the accounting: `GET /usage` shows the share of the month used and what is left.
Failed renders used nothing. Tell the user where the month stands.

**Where this goes wrong:** concluding from one post; comparing a two-day-old post with a
three-week-old one; optimising `views` when the user is paid in `signups`; regenerating from a stale
brand context after the site changed — run `POST /brand/analyze` first.
