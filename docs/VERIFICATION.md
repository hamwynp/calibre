# Getting calibre verified by Google

calibre uses one **sensitive** scope, `https://www.googleapis.com/auth/calendar`. It is not a
*restricted* scope, so verification needs no paid security assessment: a homepage, a privacy policy,
proof you own the domain, a demo video and a short justification. Review usually takes a few days
to a few weeks. Until it passes, the app still works for up to 100 users, behind an "unverified
app" warning.

The homepage and privacy policy live in [`site/`](site/) and are published by
`.github/workflows/pages.yml`:

- Homepage: <https://hamwynp.github.io/calibre/>
- Privacy policy: <https://hamwynp.github.io/calibre/privacy.html>
- Logo (120 × 120): [`site/logo-120.png`](site/logo-120.png)

Keep the privacy policy true: if calibre starts sending data anywhere new, update it first.

## 1. Prove you own the domain (Search Console)

Google wants the homepage's domain to be verified by the **same Google account that owns the Cloud
project**.

1. Open <https://search.google.com/search-console> with that account → **Add property** →
   **URL prefix** → `https://hamwynp.github.io/`.
2. Choose **HTML file** and download the `google….html` file it gives you.
3. That file must be served at `https://hamwynp.github.io/google….html` (the root, not under
   `/calibre/`). The root of `hamwynp.github.io` is served by a repository named
   `hamwynp/hamwynp.github.io`: create it (public), add the file, and turn on Pages for it
   (Settings → Pages → Deploy from branch → `main` / root).
4. Back in Search Console, press **Verify**.

> Using your own domain instead (for example `calibre.app`, about $10/year) avoids any doubt about
> shared hosts: point it at GitHub Pages (add a `CNAME` file to `site/`), verify it in Search
> Console with a DNS TXT record, and use it everywhere below.

## 2. Branding (Google Auth Platform → Branding)

| Field | Value |
| --- | --- |
| App name | `calibre` (must match the homepage; don't use "Google" in it) |
| User support email | your email |
| App logo | `docs/site/logo-120.png` |
| Application home page | `https://hamwynp.github.io/calibre/` |
| Privacy policy link | `https://hamwynp.github.io/calibre/privacy.html` |
| Terms of service | leave empty (optional) |
| Authorized domains | `hamwynp.github.io` |
| Developer contact | your email |

## 3. Data access

Scopes listed must be exactly one: `https://www.googleapis.com/auth/calendar`. Remove any other.

**Justification** (paste):

> calibre is a desktop calendar client for Google Calendar (Linux, macOS, Windows). Users view all
> of their calendars and events, create, edit, move, resize and delete events (including repeating
> events), respond to invitations, and search their events. These actions need read and write
> access to the user's calendars and events, which narrower scopes do not cover: calendar.events
> cannot list the user's calendars, and calendar.readonly cannot make changes. All data goes
> directly between the user's computer and Google's API; nothing is sent to the developer or any
> third party.

## 4. Demo video

Record the screen, upload to YouTube as **Unlisted**, and paste the link. Keep it 2–4 minutes; no
narration needed, but captions help. Use a test Google account, not your real calendar. Shots, in
order:

1. The homepage (`hamwynp.github.io/calibre`), then the privacy policy page.
2. Launch calibre, signed out. Press **Sign in with Google**.
3. In the browser: the **Google sign-in and consent screen**. Before approving, click into the
   address bar so the full URL is visible, and zoom in on the `client_id=…` part. It must
   match the client ID of the project you are submitting. Show the app name "calibre" and the
   calendar permission on the consent screen, then approve.
4. Back in calibre: the week view loading the calendars and events (shows **reading** calendars).
5. Create an event with `a` (title, time, calendar), then show it in calibre, and in Google
   Calendar on the web to prove it reached Google.
6. Edit it (`e`): change the time and add a place. Drag it to another day.
7. Open an invitation's details and answer **Yes** (shows RSVP).
8. Search with `/`.
9. Delete the event (`x`) and show it is gone from Google Calendar on the web.
10. Sign out, and show calibre's entry gone from <https://myaccount.google.com/permissions>.

## 5. Submit

Google Auth Platform → **Audience** → **Publish app** (Testing → In production) → **Prepare for
verification**, fill in the above, submit. Google replies by email (to the developer contact);
answer quickly, since the usual asks are small: a video re-take showing the client ID, or a wording
change in the privacy policy.

## 6. Ship it

Once verified, add the client to the repository secrets so release builds sign in without any setup:

```sh
gh secret set CALIBRE_GOOGLE_CLIENT_ID      # paste the client ID
gh secret set CALIBRE_GOOGLE_CLIENT_SECRET  # paste the client secret
```

For desktop apps Google treats the client secret as not confidential (anyone can extract it from an
installed app), so building it into public installers is the expected setup. Then tag a release.
