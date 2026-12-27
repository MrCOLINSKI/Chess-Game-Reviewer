# Running Hindsight without a developer

The site is at https://hindsight-chess.pages.dev. It runs by itself: nothing needs renewing or
restarting, and if an update fails the last working version stays online.

## What must stay alive

| What | Why |
|---|---|
| The GitHub account (repository `Chess-Game-Reviewer`) | Holds the code and publishes updates |
| The Cloudflare account (Pages project `hindsight-chess`) | Runs the site and stores the profiles |
| The e-mail address behind both | Password resets |

Turn on two-factor sign-in for both and keep the recovery codes somewhere safe.

## Check once

- **The Cloudflare key's expiry date.** Cloudflare > your profile > API Tokens. When it expires the
  site stays up, but updates stop going live. To renew: create a token with *Account > Cloudflare
  Pages > Edit*, then on GitHub: repository > Settings > Secrets and variables > Actions >
  `CLOUDFLARE_API_TOKEN` > update. Never put the key anywhere else.
- **"Fail open".** Cloudflare > Workers & Pages > hindsight-chess > Settings > Runtime. With *Fail
  open* the site stays up when the free daily limit is reached and only profiles pause.

## Undo a bad update

1. Cloudflare > Workers & Pages > hindsight-chess > Deployments.
2. The three dots next to an older one that worked > *Rollback to this deployment*. It is instant.
3. The next change pushed to `main` goes live again, so the bad change has to be taken out of
   `main` too (on GitHub: open the commit's pull request or commit and revert it).

## Change something

- Small text: on GitHub open the file, click the pencil, commit to `main`. Course lessons are in
  `core/data/courses.txt`, pages in `web/src/pages/`.
- Anything bigger: a developer or a coding assistant, starting from `README.md` and
  `docs/development.md`.
- Every change to `main` is tested, then goes live in 5 to 10 minutes. GitHub > Actions shows it.
  If a test fails, nothing changes on the site.

Publish again without a change: GitHub > Actions > *Deploy to Cloudflare Pages* > *Run workflow*.
Don't use *Re-run jobs* on an old run: that publishes the old version.

## When something looks wrong

| What you see | What it means |
|---|---|
| Red cross on **check** | A code style or logic test failed. The site is unaffected. |
| Red cross on **Browser tests** | The new version misbehaves. The site is unaffected. If nothing in the site changed, Chrome did: *Run workflow* has a box to skip these tests. |
| "wrangler failed" three times | Usually the Cloudflare key expired (see above). |
| Visitors see "chess.com is rate-limiting requests" or "returned an error" | chess.com or Lichess, not this site. If it lasts for days, their service changed. |
| Sign-in and syncing fail for everyone, the rest works | The free daily limit on saves (1,000 for the whole site) is used up. It resets at midnight UTC. If it happens often, Cloudflare's paid Workers plan lifts it. |

## Limits of the free plan

- 1,000 profile saves a day for everyone together.
- 100,000 requests a day, enough for roughly 14,000 new visitors a day.
- A profile not used for 180 days has to sign in again. Its progress is kept.

There are no backups of profiles outside Cloudflare. Deleting the `PROFILES` storage there deletes
everyone's progress on the server for good.

## Where progress is stored

Profiles and sign-ins are in Cloudflare KV (1,000 writes a day on the free plan). Progress goes to a
D1 database when one is bound to the Pages project as `PROGRESS_DB` (100,000 writes a day), and to
KV when none is. Once it is bound, leave it: newer progress is only in the database.
